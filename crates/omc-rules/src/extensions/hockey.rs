//! Hockey, ported from OpenMTM2 `src/game/extensions/hockey.js` (docs/EXTENSIONS.md): two teams of trucks and the puck
//! on Breakneck Ridge's frozen lake in Snow, first to a number of goals. An addition; the game has the rink's puck and
//! goals but no game on them.
//!
//! The rink is read from the level (`hockey_rink`): the puck, the two goal frames and the posts at their mouths, the
//! ice from the water level, and boards round it 8 ft inside the shore. The rules (`create_hockey`, `hockey_step`) run
//! in the simulation after the race tick (`omc-sim` `extensions::hockey`); the screen draws the boards and tints the
//! goals. Positions are game feet; the rink's own frame is `a` along the line from the red goal to the blue one and `b`
//! across it. Soccer (`super::soccer`) plays these rules on a pitch read in the rink's shape.
//!
//! The rink travels in the simulation's payload as the JS's plain object, so `Rink` keeps its field names.

#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::net_wire::{by_vehicle, from_vehicles, local_index, vehicle_index};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use super::teams::{TEAM_COLOURS, TEAM_NAMES};

pub const HOCKEY_TRACK: &str = super::HOCKEY_TRACK;
/// Snow: the lake is frozen.
pub const HOCKEY_WEATHER: u32 = super::HOCKEY_WEATHER;
pub const DEFAULT_GOALS: u32 = 3;
/// The game's time limit by default, minutes (0: none).
pub const DEFAULT_TIME_LIMIT_MIN: u32 = 10;
pub const PUCK_MODEL: &str = "HPUCK.BIN";
pub const GOAL_MODEL: &str = "HPOST3.BIN";
/// Frozen water (ground type 8) and what the trucks take it as on the rink: gravel (type 7).
pub const FROZEN_SURFACE: i32 = 800;
pub const RINK_SURFACE: i32 = 700;
pub const BOARD_HEIGHT_FT: f64 = 8.0;
pub const BOARD_THICK_FT: f64 = 2.0;
/// Play goes on this long after a goal, and the face-off holds the trucks this long.
pub const CELEBRATE_S: f64 = 2.5;
pub const FACEOFF_HOLD_S: f64 = 3.0;
/// A truck's body origin over the ice at the face-off, as a grid slot holds it over the ground.
pub const RIDE_FT: f64 = 6.0;
/// A truck this far outside the boards for this long is put back at its face-off spot.
pub const ESCAPE_FT: f64 = 4.0;
pub const ESCAPE_S: f64 = 2.0;
/// How far from the puck the helicopter sets a truck down at the centre.
pub const HELI_CLEAR_FT: f64 = 30.0;

const POST_REACH_FT: f64 = 45.0;
const POST_HALF_FT: f64 = 2.0;
const BOARD_INSET_FT: f64 = 8.0;
const CORNER_MIN_FT: f64 = 20.0;
const CORNER_MAX_FT: f64 = 120.0;
const CORNER_STEP_FT: f64 = 10.0;
const SCAN_STEP_FT: f64 = 2.0;
const SCAN_MAX_FT: f64 = 1500.0;
const PUCK_LIFT_FT: f64 = 0.3;
const OUT_PAST_FT: f64 = 20.0;
const OUT_UNDER_FT: f64 = 6.0;
const OUT_OVER_FT: f64 = 200.0;
/// A puck hanging still is one that moved under STUCK_MOVE_FT while more than STUCK_RISE_FT over its face-off height.
const STUCK_MOVE_FT: f64 = 1.0;
const STUCK_RISE_FT: f64 = 3.0;
/// A team's face-off spots, (along toward its own goal, across), feet from the centre; past the fourth for more than
/// eight trucks.
const SPOTS: [[f64; 2]; 16] = [
    [40.0, 28.0], [40.0, -28.0], [95.0, 55.0], [95.0, -55.0], [95.0, 0.0], [40.0, 84.0], [40.0, -84.0], [95.0, 110.0], [95.0, -110.0],
    [135.0, 28.0], [135.0, -28.0], [135.0, 84.0], [135.0, -84.0], [67.0, 0.0], [67.0, 56.0], [67.0, -56.0],
];
const STAND_FT: f64 = 14.0;
const DEFEND_FT: f64 = 60.0;
/// Lined up behind the puck: the cosine to start driving through it, and to keep on; and facing it.
const THROUGH_ENTER: f64 = 0.85;
const THROUGH_HOLD: f64 = 0.6;
const FACING_ENTER: f64 = 0.8;
const FACING_HOLD: f64 = 0.5;
/// The speed a truck carries the puck at, ft/s.
const CARRY_SPEED: f64 = 40.0;
/// The least share of its speed a truck keeps in a sharp turn on the ice (game/rumble-ai.js `driveToPoint`).
pub const TURN_FLOOR: f64 = 0.12;
const BACK_PER_MISS_FT: f64 = 40.0;
const WRONG_SIDE: f64 = 0.0;
/// A rink truck still under throttle this long gets `NUDGE_FT_S` the way its gear drives.
pub const NUDGE_AFTER_S: f64 = 0.5;
pub const NUDGE_FT_S: f64 = 0.6;
const WING_BACK_FT: f64 = 70.0;
const WING_WIDE_FT: f64 = 55.0;
const ATTACK_SWAP_FT: f64 = 25.0;

/// How the computer trucks play (`hockey_aim`): Hockey's are for trucks sliding on the ice; Soccer has its own
/// (soccer.js `SOCCER_TUNE`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tune {
    pub stand_ft: f64,
    pub back_per_miss_ft: f64,
    pub defend_ft: f64,
    pub wing_back_ft: f64,
    pub wing_wide_ft: f64,
    pub carry_speed: f64,
    pub direct_ft: f64,
    pub chase_ft: f64,
}

/// `HOCKEY_TUNE`.
pub const HOCKEY_TUNE: Tune = Tune {
    stand_ft: STAND_FT,
    back_per_miss_ft: BACK_PER_MISS_FT,
    defend_ft: DEFEND_FT,
    wing_back_ft: WING_BACK_FT,
    wing_wide_ft: WING_WIDE_FT,
    carry_speed: CARRY_SPEED,
    direct_ft: 0.0,
    chase_ft: 0.0,
};

/// How a mode's computer trucks drive (game/rumble-ai.js `driveToPoint`'s options): backing up, the turn floor, and
/// breaking out of circling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Driving {
    pub back: bool,
    pub turn_floor: f64,
    pub orbit_break: bool,
}

/// Hockey's driving on the ice: no backing up, the ice's turn floor.
pub const HOCKEY_DRIVE: Driving = Driving { back: false, turn_floor: TURN_FLOOR, orbit_break: false };

/// A level box as `hockey_rink` and `soccer_pitch` read it (`{ modelName, type, positionFt, bounds, sitIndex, psi }`,
/// worker/track-build.js `sim.boxes`, and the goal frames among the drawn objects, `rinkBoxes`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RinkBox {
    pub model_name: String,
    pub box_type: i32,
    pub sit_index: Option<i64>,
    pub position_ft: Option<[f64; 3]>,
    pub psi: Option<f64>,
    pub bounds: Option<Bounds>,
}

/// A model's bounds, feet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// The rink's frame: its centre, `u` along it and `v` across.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub centre: [f64; 2],
    pub u: [f64; 2],
    pub v: [f64; 2],
}

/// A goal: its team (the one defending it), where its line lies along the rink and which way is out, its mouth
/// across, its frame's top, where it stands, its frame's box and (Soccer) the posts to tint.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub team: u32,
    pub along: f64,
    pub out: f64,
    pub mouth: [f64; 2],
    pub top: f64,
    pub pos: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sit_index: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Vec<Option<i64>>>,
}

/// How far the rink reaches in its frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extent {
    pub min_a: f64,
    pub max_a: f64,
    pub min_b: f64,
    pub max_b: f64,
}

/// A wall as the simulation takes it (`{ pos, size, psi }`, the box's z along it) and its ends, for drawing: Hockey's
/// boards, Soccer's walls only the ball meets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub pos: [f64; 3],
    pub size: [f64; 3],
    pub psi: f64,
}

/// The puck (Soccer's ball): its box, its reach, its turn and where it faces off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Puck {
    #[serde(default)]
    pub sit_index: Option<i64>,
    pub radius: f64,
    #[serde(default)]
    pub psi: f64,
    pub start: [f64; 3],
}

/// The rink (`hockeyRink`, or soccer.js `soccerPitch` in its shape).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rink {
    pub frame: Frame,
    pub centre: [f64; 2],
    pub ice_ft: f64,
    pub goals: Vec<Goal>,
    pub extent: Extent,
    pub boards: Vec<Board>,
    pub puck: Puck,
    /// Soccer: walls only the ball meets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ball_walls: Option<Vec<Board>>,
    /// How far past a goal line and a touchline the puck is out (else 20 ft), and how long it may hang still in the
    /// air before it is out (none: never).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_past: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_out_past: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_s: Option<f64>,
}

impl Rink {
    /// The rink from the simulation's payload (`payload.rink`).
    pub fn from_value(v: &Value) -> Option<Rink> {
        serde_json::from_value(v.clone()).ok()
    }
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// A point in the rink's frame: `{ a, b }`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Local {
    pub a: f64,
    pub b: f64,
}

/// A point in the rink's frame (`toLocal`).
pub fn to_local(f: &Frame, x: f64, z: f64) -> Local {
    let (dx, dz) = (x - f.centre[0], z - f.centre[1]);
    Local { a: dx * f.u[0] + dz * f.u[1], b: dx * f.v[0] + dz * f.v[1] }
}

/// A point of the rink's frame in the world, `[x, z]` (`toWorld`).
pub fn to_world(f: &Frame, a: f64, b: f64) -> [f64; 2] {
    [f.centre[0] + f.u[0] * a + f.v[0] * b, f.centre[1] + f.u[1] * a + f.v[1] * b]
}

fn hyp(x: f64, z: f64) -> f64 {
    x.hypot(z)
}

/// The rink from the level's boxes, the ground's height without Snow's ice `ground_at(x, z)` and the water level
/// (`hockeyRink`). None when the level has no puck, not two goal frames, or no water.
pub fn hockey_rink(boxes: &[RinkBox], ground_at: &dyn Fn(f64, f64) -> f64, ice_ft: Option<f64>) -> Option<Rink> {
    let ice_ft = ice_ft?;
    let puck_box = boxes.iter().find(|b| b.model_name == PUCK_MODEL && b.position_ft.is_some())?;
    let mut frames: Vec<&RinkBox> = boxes.iter().filter(|b| b.model_name == GOAL_MODEL && b.position_ft.is_some()).collect();
    if frames.len() != 2 {
        return None;
    }
    frames.sort_by(|p, q| p.position_ft.unwrap()[0].total_cmp(&q.position_ft.unwrap()[0]));
    let (f0, f1) = (frames[0].position_ft.unwrap(), frames[1].position_ft.unwrap());
    let centre = [(f0[0] + f1[0]) / 2.0, (f0[2] + f1[2]) / 2.0];
    let length = hyp(f1[0] - f0[0], f1[2] - f0[2]);
    if !(length > 0.0) {
        return None;
    }
    let u = [(f1[0] - f0[0]) / length, (f1[2] - f0[2]) / length];
    let v = [-u[1], u[0]];
    let frame = Frame { centre, u, v };

    // The goals: red (team 0) defends the one at the low-x end, whose outside is toward -a.
    let goals: Vec<Goal> = frames
        .iter()
        .enumerate()
        .map(|(team, f)| {
            let p = f.position_ft.unwrap();
            let at = to_local(&frame, p[0], p[2]);
            let posts: Vec<f64> = boxes
                .iter()
                .filter(|b| b.model_name.is_empty() && b.box_type == 0)
                .filter_map(|b| b.position_ft)
                .filter(|q| hyp(q[0] - p[0], q[2] - p[2]) < POST_REACH_FT)
                .map(|q| to_local(&frame, q[0], q[2]).b)
                .collect();
            let half = f.bounds.map_or(25.0, |b| (b.max[0] - b.min[0]) * 0.4);
            let mouth = if posts.len() >= 2 {
                [posts.iter().copied().fold(f64::INFINITY, f64::min) + POST_HALF_FT, posts.iter().copied().fold(f64::NEG_INFINITY, f64::max) - POST_HALF_FT]
            } else {
                [at.b - half, at.b + half]
            };
            Goal {
                team: team as u32,
                along: at.a,
                out: if team == 0 { -1.0 } else { 1.0 },
                mouth,
                top: p[1] + f.bounds.map_or(20.0, |b| b.max[1]),
                pos: [p[0], p[2]],
                sit_index: f.sit_index,
                tint: None,
            }
        })
        .collect();

    // How far the ice reaches from the centre each way, and the boards that far less the inset.
    let on_ice = |a: f64, b: f64| {
        let [x, z] = to_world(&frame, a, b);
        ground_at(x, z) < ice_ft
    };
    let reach = |da: f64, db: f64| {
        let mut d = 0.0;
        while d < SCAN_MAX_FT && on_ice(da * d, db * d) {
            d += SCAN_STEP_FT;
        }
        d - BOARD_INSET_FT
    };
    let extent = Extent { min_a: -reach(-1.0, 0.0), max_a: reach(1.0, 0.0), min_b: -reach(0.0, -1.0), max_b: reach(0.0, 1.0) };
    // Each corner cut at 45 degrees, as far as needed for the cut's middle to lie on the ice.
    let corner = |a: f64, b: f64, sa: f64, sb: f64| {
        let mut c = CORNER_MIN_FT;
        while c < CORNER_MAX_FT && !on_ice(a - sa * c / 2.0, b - sb * c / 2.0) {
            c += CORNER_STEP_FT;
        }
        c
    };
    let Extent { min_a, max_a, min_b, max_b } = extent;
    let (c0, c1, c2, c3) = (corner(min_a, min_b, -1.0, -1.0), corner(max_a, min_b, 1.0, -1.0), corner(max_a, max_b, 1.0, 1.0), corner(min_a, max_b, -1.0, 1.0));
    let outline = [
        [min_a + c0, min_b],
        [max_a - c1, min_b],
        [max_a, min_b + c1],
        [max_a, max_b - c2],
        [max_a - c2, max_b],
        [min_a + c3, max_b],
        [min_a, max_b - c3],
        [min_a, min_b + c0],
    ];
    let boards = (0..outline.len()).map(|i| board(&frame, outline[i], outline[(i + 1) % outline.len()], ice_ft)).collect();

    let bounds = puck_box.bounds.unwrap_or(Bounds { min: [-12.0, -4.0, -12.0], max: [12.0, 4.0, 12.0] });
    let half = [(bounds.max[0] - bounds.min[0]) / 2.0, (bounds.max[1] - bounds.min[1]) / 2.0, (bounds.max[2] - bounds.min[2]) / 2.0];
    Some(Rink {
        frame,
        centre,
        ice_ft,
        goals,
        extent,
        boards,
        puck: Puck { sit_index: puck_box.sit_index, radius: half[0].max(half[2]), psi: puck_box.psi.unwrap_or(0.0), start: [centre[0], ice_ft + half[1] + PUCK_LIFT_FT, centre[1]] },
        ball_walls: None,
        out_past: None,
        side_out_past: None,
        stuck_s: None,
    })
}

/// One board from `p` to `q` (rink frame), its inner face on that line (`board`).
fn board(frame: &Frame, p: [f64; 2], q: [f64; 2], ice_ft: f64) -> Board {
    let ([x0, z0], [x1, z1]) = (to_world(frame, p[0], p[1]), to_world(frame, q[0], q[1]));
    let length = hyp(x1 - x0, z1 - z0);
    let dir = [(x1 - x0) / length, (z1 - z0) / length];
    // Outward: away from the rink's centre.
    let mut n = [dir[1], -dir[0]];
    let mid = [(x0 + x1) / 2.0, (z0 + z1) / 2.0];
    if n[0] * (mid[0] - frame.centre[0]) + n[1] * (mid[1] - frame.centre[1]) < 0.0 {
        n = [-n[0], -n[1]];
    }
    Board {
        from: [x0, z0],
        to: [x1, z1],
        pos: [mid[0] + n[0] * BOARD_THICK_FT / 2.0, ice_ft + BOARD_HEIGHT_FT / 2.0, mid[1] + n[1] * BOARD_THICK_FT / 2.0],
        size: [BOARD_THICK_FT, BOARD_HEIGHT_FT, length + BOARD_THICK_FT],
        psi: dir[0].atan2(dir[1]),
    }
}

/// The teams of `count` trucks, the player's first (`hockeyTeams`, teams.js `twoTeams`).
pub fn hockey_teams(count: usize, random: &mut dyn FnMut() -> f64) -> Vec<u32> {
    super::teams::two_teams(count, random)
}

/// A place to set a truck down: where, and its heading.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub pos: [f64; 3],
    pub heading: f64,
}

/// Where truck `i` of `teams` faces off, on its own half facing the other goal (`hockeySpot`).
pub fn hockey_spot(rink: &Rink, teams: &[u32], i: usize) -> Spot {
    let team = teams[i];
    let nth = teams[..i].iter().filter(|&&t| t == team).count();
    let [back, across] = SPOTS.get(nth).copied().unwrap_or_else(|| {
        let past = nth - SPOTS.len();
        [165.0 + 30.0 * (past / 10) as f64, ((past % 10) as f64 - 4.5) * 28.0]
    });
    let own = &rink.goals[team as usize];
    // Toward its own goal is `own.out` along the rink.
    let [x, z] = to_world(&rink.frame, own.out * back, across);
    let facing = [-own.out * rink.frame.u[0], -own.out * rink.frame.u[1]];
    Spot { pos: [x, rink.ice_ft + RIDE_FT, z], heading: facing[0].atan2(facing[1]) }
}

/// Where the Helicopter key sets truck `i` down: at the rink's centre on the ice facing the other goal, or just
/// short of the puck on its own side while the puck is still there (`hockeyHeliSpot`).
pub fn hockey_heli_spot(rink: &Rink, teams: &[u32], i: usize, puck_pos: Option<[f64; 3]>) -> Spot {
    let own = &rink.goals[teams[i] as usize];
    let facing = [-own.out * rink.frame.u[0], -own.out * rink.frame.u[1]];
    let [mut x, mut z] = rink.centre;
    if let Some(p) = puck_pos {
        if (p[0] - x).hypot(p[2] - z) < HELI_CLEAR_FT {
            x -= facing[0] * HELI_CLEAR_FT;
            z -= facing[1] * HELI_CLEAR_FT;
        }
    }
    Spot { pos: [x, rink.ice_ft, z], heading: facing[0].atan2(facing[1]) }
}

/// The game's phase.
pub const PLAY: &str = "play";
pub const GOAL: &str = "goal";
pub const FACEOFF: &str = "faceoff";
pub const OVER: &str = "over";

/// The last event: a goal (the team it counts for, the scorer, the truck that put it in its own goal), the puck out
/// of the rink, or sudden death.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HockeyEvent {
    Goal { team: u32, scorer: i64, own: i64 },
    Out,
    Sudden,
}

impl HockeyEvent {
    pub fn to_value(self) -> Value {
        match self {
            HockeyEvent::Goal { team, scorer, own } => json!({ "kind": "goal", "team": team, "scorer": scorer, "own": own }),
            HockeyEvent::Out => json!({ "kind": "out" }),
            HockeyEvent::Sudden => json!({ "kind": "sudden" }),
        }
    }
    pub fn from_value(v: &Value) -> Option<HockeyEvent> {
        let int = |k: &str, d: f64| v.get(k).and_then(Value::as_f64).unwrap_or(d);
        match v.get("kind")?.as_str()? {
            "goal" => Some(HockeyEvent::Goal { team: int("team", 0.0) as u32, scorer: int("scorer", -1.0) as i64, own: int("own", -1.0) as i64 }),
            "out" => Some(HockeyEvent::Out),
            "sudden" => Some(HockeyEvent::Sudden),
            _ => None,
        }
    }
}

/// What a step asks of the runtime: the face-off (trucks and puck back), or the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HockeyAction {
    Reset,
    Over,
}

/// A game of Hockey (`createHockey`).
#[derive(Debug, Clone, PartialEq)]
pub struct Hockey {
    pub rink: Rink,
    pub teams: Vec<u32>,
    pub target: u32,
    pub score: [u32; 2],
    pub goals: Vec<u32>,
    pub phase: &'static str,
    pub timer: f64,
    /// The time limit (seconds, 0 none), the time played, and whether the game is in sudden death.
    pub limit: f64,
    pub elapsed: f64,
    pub sudden_death_on: bool,
    pub sudden_death: bool,
    /// The truck that touched the puck last, or -1.
    pub last_touch: i64,
    pub event: Option<HockeyEvent>,
    pub events: u32,
    pub prev: Option<Local>,
    /// A puck hanging still: where, and how long.
    pub still: Option<([f64; 3], f64)>,
    /// Each team's attacker (`hockeyRoles`).
    pub attackers: [i64; 2],
}

/// The phase by its name.
pub fn phase_of(s: &str) -> &'static str {
    match s {
        GOAL => GOAL,
        FACEOFF => FACEOFF,
        OVER => OVER,
        _ => PLAY,
    }
}

/// A game: `teams[i]` truck i's team, `target` the goals that win it, `minutes` a time limit (0 none) and whether a
/// tie when it runs out plays on to the next goal (`createHockey`).
pub fn create_hockey(rink: &Rink, teams: &[u32], target: f64, minutes: f64, sudden_death: bool) -> Hockey {
    let minutes = if minutes.is_finite() { minutes.max(0.0) } else { 0.0 };
    let target = if target.is_finite() && target.trunc() != 0.0 { target.trunc() } else { DEFAULT_GOALS as f64 };
    Hockey {
        rink: rink.clone(),
        teams: teams.to_vec(),
        target: target.max(1.0) as u32,
        score: [0, 0],
        goals: vec![0; teams.len()],
        phase: PLAY,
        timer: 0.0,
        limit: minutes * 60.0,
        elapsed: 0.0,
        sudden_death_on: sudden_death,
        sudden_death: false,
        last_touch: -1,
        event: None,
        events: 0,
        prev: None,
        still: None,
        attackers: [-1, -1],
    }
}

/// Seconds left on the clock, or none without a time limit (`hockeyTimeLeft`).
pub fn hockey_time_left(h: &Hockey) -> Option<f64> {
    (h.limit > 0.0).then(|| (h.limit - h.elapsed).max(0.0))
}

/// The winning team once the game is over: 0 or 1, or -1 for a draw (`hockeyWinner`).
pub fn hockey_winner(h: &Hockey) -> i64 {
    if h.score[0] == h.score[1] {
        -1
    } else if h.score[0] > h.score[1] {
        0
    } else {
        1
    }
}

/// The clock has run out: the side ahead wins; level, sudden death begins, or without it a draw (`timeUp`).
fn time_up(h: &mut Hockey) -> Option<HockeyAction> {
    if h.sudden_death || !(h.limit > 0.0) || h.elapsed < h.limit {
        return None;
    }
    if h.score[0] == h.score[1] && h.sudden_death_on {
        h.sudden_death = true;
        h.event = Some(HockeyEvent::Sudden);
        h.events += 1;
        return None;
    }
    h.phase = OVER;
    Some(HockeyAction::Over)
}

/// One step of play once the race runs, with the puck's position: goals, the pause after one, the face-off, the clock
/// and sudden death (`hockeyStep`).
pub fn hockey_step(h: &mut Hockey, puck_pos: [f64; 3], dt: f64) -> Option<HockeyAction> {
    let at = to_local(&h.rink.frame, puck_pos[0], puck_pos[2]);
    let prev = h.prev;
    h.prev = Some(at);
    if h.phase == OVER {
        return None;
    }
    h.elapsed += dt;
    if h.phase == GOAL {
        h.timer -= dt;
        if h.timer > 0.0 {
            return None;
        }
        // The target reached, or a goal in sudden death, ends it; so does a clock that ran out during the celebration.
        if h.score.iter().any(|&s| s >= h.target) || h.sudden_death {
            h.phase = OVER;
            return Some(HockeyAction::Over);
        }
        if time_up(h) == Some(HockeyAction::Over) {
            return Some(HockeyAction::Over);
        }
        return Some(face_off(h));
    }
    if time_up(h) == Some(HockeyAction::Over) {
        return Some(HockeyAction::Over);
    }
    if h.phase == FACEOFF {
        h.timer -= dt;
        if h.timer <= 0.0 {
            h.phase = PLAY;
        }
        return None;
    }
    let r = h.rink.puck.radius;
    if let Some(prev) = prev {
        for g in &h.rink.goals {
            let (past, before) = ((at.a - g.along) * g.out, (prev.a - g.along) * g.out);
            if !(before < r && past >= r && at.b > g.mouth[0] && at.b < g.mouth[1] && puck_pos[1] < g.top) {
                continue;
            }
            let team = 1 - g.team;
            let toucher = h.last_touch;
            let scorer = if toucher >= 0 && h.teams.get(toucher as usize) == Some(&team) { toucher } else { -1 };
            h.score[team as usize] += 1;
            if scorer >= 0 {
                h.goals[scorer as usize] += 1;
            }
            h.event = Some(HockeyEvent::Goal { team, scorer, own: if toucher >= 0 && scorer < 0 { toucher } else { -1 } });
            h.events += 1;
            h.phase = GOAL;
            h.timer = CELEBRATE_S;
            return None;
        }
    }
    let Extent { min_a, max_a, min_b, max_b } = h.rink.extent;
    // A rink may say how far past its edge the puck is out (Soccer's ball: just over the goal line or a touchline).
    let (past, side) = (h.rink.out_past.unwrap_or(OUT_PAST_FT), h.rink.side_out_past.unwrap_or(OUT_PAST_FT));
    // A rink may also call the puck out when it hangs still off the ground (Soccer's ball caught in a wall it only meets).
    let mut stuck = false;
    if let Some(stuck_s) = h.rink.stuck_s.filter(|s| *s != 0.0) {
        let still = h.still.is_some_and(|(p, _)| (puck_pos[0] - p[0]).hypot(puck_pos[1] - p[1]).hypot(puck_pos[2] - p[2]) < STUCK_MOVE_FT);
        let up = puck_pos[1] - h.rink.puck.start[1] > STUCK_RISE_FT;
        if !up {
            h.still = None;
        } else if !still {
            h.still = Some((puck_pos, 0.0));
        } else if let Some((_, t)) = h.still.as_mut() {
            *t += dt;
        }
        stuck = h.still.is_some_and(|(_, t)| t >= stuck_s);
    }
    let out = stuck
        || at.a < min_a - past
        || at.a > max_a + past
        || at.b < min_b - side
        || at.b > max_b + side
        || puck_pos[1] < h.rink.ice_ft - OUT_UNDER_FT
        || puck_pos[1] > h.rink.ice_ft + OUT_OVER_FT;
    if out {
        h.event = Some(HockeyEvent::Out);
        h.events += 1;
        return Some(face_off(h));
    }
    None
}

fn face_off(h: &mut Hockey) -> HockeyAction {
    h.phase = FACEOFF;
    h.timer = FACEOFF_HOLD_S;
    h.last_touch = -1;
    h.prev = None;
    h.still = None;
    HockeyAction::Reset
}

/// Whether a position is outside the boards by more than `margin` feet, the cut corners counting as square
/// (`outsideRink`).
pub fn outside_rink(rink: &Rink, pos: &[f64; 3], margin: f64) -> bool {
    let Local { a, b } = to_local(&rink.frame, pos[0], pos[2]);
    let e = rink.extent;
    a < e.min_a - margin || a > e.max_a + margin || b < e.min_b - margin || b > e.max_b + margin
}

/// Whether the trucks are held (the face-off; `hockeyHeld`).
pub fn hockey_held(h: &Hockey) -> bool {
    h.phase == FACEOFF
}

/// Each truck's place: by its team's score, then its own goals, then the entry order (`hockeyPlaces`).
pub fn hockey_places(h: &Hockey) -> Vec<u32> {
    let n = h.teams.len();
    let mut order: Vec<usize> = (0..n).collect();
    let team_score = |i: usize| h.score[h.teams[i] as usize & 1] as i64;
    order.sort_by(|&i, &j| (team_score(j) - team_score(i)).cmp(&0).then((h.goals[j] as i64 - h.goals[i] as i64).cmp(&0)).then(i.cmp(&j)));
    let mut places = vec![0; n];
    for (k, &i) in order.iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

/// A truck's part in its team this step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Attack,
    Wing,
    Defend,
}

/// Each truck's part in its team, and its side (`hockeyRoles`): the truck nearest the puck attacks, a team of three or
/// more keeps its last computer truck back to defend, the rest are wings on alternate sides behind the attack. The
/// attacker stays so until a teammate is 25 ft nearer the puck. `cpu[i]` says which trucks are driven.
pub fn hockey_roles(h: &mut Hockey, positions: &[[f64; 3]], cpu: &[bool], puck: [f64; 3]) -> Vec<(Role, f64)> {
    let mut roles = vec![(Role::Attack, 1.0); h.teams.len()];
    let near = |i: usize| hyp(positions[i][0] - puck[0], positions[i][2] - puck[2]);
    for team in [0u32, 1] {
        let mine: Vec<usize> = (0..h.teams.len()).filter(|&i| h.teams[i] == team).collect();
        let cpus: Vec<usize> = mine.iter().copied().filter(|&i| cpu.get(i).copied().unwrap_or(false)).collect();
        let defender = if mine.len() >= 3 && !cpus.is_empty() { cpus[cpus.len() - 1] as i64 } else { -1 };
        let field: Vec<usize> = mine.iter().copied().filter(|&i| i as i64 != defender).collect();
        let mut attacker = if field.iter().any(|&i| i as i64 == h.attackers[team as usize]) { h.attackers[team as usize] } else { -1 };
        for &i in &field {
            if attacker < 0 || near(i) < near(attacker as usize) - ATTACK_SWAP_FT {
                attacker = i as i64;
            }
        }
        h.attackers[team as usize] = attacker;
        let mut side = 1.0;
        for &i in &mine {
            if i as i64 == defender {
                roles[i] = (Role::Defend, 1.0);
            } else if i as i64 != attacker {
                roles[i] = (Role::Wing, side);
                side = -side;
            }
        }
    }
    roles
}

/// Where a computer truck drives and how fast (ft/s) (`hockeyAim`): the attack gets behind the puck on the line from
/// the goal it attacks, then once lined up and facing it carries it on its nose into the goal; from the wrong side it
/// goes round, wide. `through` keeps that between steps. A wing waits behind the play on its `side`; a defender stays
/// in front of its own goal while the puck is in the other half.
#[allow(clippy::too_many_arguments)]
pub fn hockey_aim(rink: &Rink, team: u32, role: Role, pos: [f64; 3], heading: f64, puck: [f64; 3], side: f64, through: &mut bool, tune: &Tune) -> ([f64; 3], f64) {
    let (frame, extent) = (&rink.frame, &rink.extent);
    let (p, t) = (to_local(frame, puck[0], puck[2]), to_local(frame, pos[0], pos[2]));
    // A wing or a defender the puck comes near plays it.
    let role = if role != Role::Attack && tune.chase_ft > 0.0 && hyp(p.a - t.a, p.b - t.b) < tune.chase_ft { Role::Attack } else { role };
    let own = &rink.goals[team as usize];
    let attack = &rink.goals[1 - team as usize];
    let at = |a: f64, b: f64| {
        let [x, z] = to_world(frame, (extent.min_a + 10.0).max((extent.max_a - 10.0).min(a)), (extent.min_b + 10.0).max((extent.max_b - 10.0).min(b)));
        [x, rink.ice_ft, z]
    };
    // Up to `top` ft/s toward a place to wait at, stopping there.
    let wait_at = |a: f64, b: f64, top: f64| {
        let d = hyp(a - t.a, b - t.b);
        (at(a, b), if d < 12.0 { 0.0 } else { 10.0f64.max(top.min(d * 0.5)) })
    };
    if role == Role::Defend && p.a * own.out < 0.0 {
        return wait_at(own.along - own.out * tune.defend_ft, (own.mouth[0] + own.mouth[1]) / 2.0, 45.0);
    }
    let goal_b = (attack.mouth[0] + attack.mouth[1]) / 2.0;
    let to_goal = match hyp(attack.along - p.a, goal_b - p.b) {
        d if d != 0.0 => d,
        _ => 1.0,
    };
    let (ua, ub) = ((attack.along - p.a) / to_goal, (goal_b - p.b) / to_goal);
    if role == Role::Wing {
        return wait_at(p.a - ua * tune.wing_back_ft - ub * side * tune.wing_wide_ft, p.b - ub * tune.wing_back_ft + ua * side * tune.wing_wide_ft, 55.0);
    }
    // How well the truck lines up behind the puck: 1 straight behind it, facing the goal through it.
    let (da, db) = (p.a - t.a, p.b - t.b);
    let dist = match hyp(da, db) {
        d if d != 0.0 => d,
        _ => 1.0,
    };
    let align = (da * ua + db * ub) / dist;
    // And how the truck faces the puck.
    let (fx, fz) = (heading.sin(), heading.cos());
    let facing = ((fx * frame.u[0] + fz * frame.u[1]) * da + (fx * frame.v[0] + fz * frame.v[1]) * db) / dist;
    let (enter, hold) = if *through { (THROUGH_HOLD, FACING_HOLD) } else { (THROUGH_ENTER, FACING_ENTER) };
    if align > enter && facing > hold {
        // Carried on the truck's nose, the puck goes where the truck steers: at the goal's mouth.
        *through = true;
        return (at(attack.along + attack.out * 10.0, goal_b), tune.carry_speed);
    }
    *through = false;
    // Close, with the puck lying toward the goal: straight through it, at a point just beyond it on its line to the goal.
    if tune.direct_ft > 0.0 && dist < tune.direct_ft && align > 0.0 {
        let beyond = rink.puck.radius + 4.0;
        return (at(p.a + ua * beyond, p.b + ub * beyond), tune.carry_speed);
    }
    // Behind the puck on its line to the goal, the farther back the worse the truck lines up; from the wrong side,
    // round it, wide, on the truck's own side.
    let back = tune.stand_ft + rink.puck.radius + tune.back_per_miss_ft * (1.0 - align);
    let (mut a, mut b) = (p.a - ua * back, p.b - ub * back);
    if align < WRONG_SIDE {
        let way = if -da * ub + db * ua <= 0.0 { 1.0 } else { -1.0 };
        let wide = rink.puck.radius + tune.stand_ft + 10.0;
        a -= ub * way * wide;
        b += ua * way * wide;
    }
    (at(a, b), 30.0f64.max(60.0f64.min(hyp(a - t.a, b - t.b) * 0.6)))
}

/// The ground as the trucks feel it on the rink: the frozen water as gravel, the rest as it is (`rinkGround`'s
/// `surface`).
pub fn rink_surface(value: i32) -> i32 {
    if value == FROZEN_SURFACE {
        RINK_SURFACE
    } else {
        value
    }
}

// ---- Over the network (docs/EXTENSIONS.md) ----

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0)
}

/// JS's `x | 0` of a wire number.
fn int(v: Option<&Value>) -> i64 {
    num(v).trunc() as i64
}

fn list(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Hockey's state as the room owner's machine sends it, the puck's pose included; truck indexes as vehicle numbers
/// (`hockeyToWire`).
pub fn hockey_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let v = |i: i64| vehicle_index(i, vehicle_of);
    let event = match s.get("event").filter(|e| e.is_object()) {
        Some(e) if e.get("kind").and_then(Value::as_str) == Some("goal") => {
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("scorer".into(), Value::from(v(int(e.get("scorer")))));
            o.insert("own".into(), Value::from(v(int(e.get("own")))));
            Value::Object(o)
        }
        Some(e) => e.clone(),
        None => Value::Null,
    };
    json!({
        "teams": by_vehicle(&list(s.get("teams")), vehicle_of), "goals": by_vehicle(&list(s.get("goals")), vehicle_of),
        "score": s.get("score").cloned().unwrap_or(json!([0, 0])), "phase": s.get("phase").cloned().unwrap_or(Value::Null),
        "timer": s.get("timer").cloned().unwrap_or(Value::Null), "lastTouch": v(int(s.get("lastTouch"))), "events": s.get("events").cloned().unwrap_or(Value::Null),
        "resets": s.get("resets").cloned().unwrap_or(Value::Null), "over": s.get("over").and_then(Value::as_bool).unwrap_or(false),
        "puck": s.get("puck").cloned().unwrap_or(Value::Null), "elapsed": num(s.get("elapsed")), "suddenDeath": s.get("suddenDeath").and_then(Value::as_bool).unwrap_or(false),
        "event": event,
    })
}

/// The owner's Hockey state in this machine's truck order, `count` trucks (`hockeyFromWire`).
pub fn hockey_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let i = |vehicle: i64| if vehicle <= 0 { -1 } else { local_index(vehicle as u32, local_of) };
    let event = match d.get("event").filter(|e| e.is_object()) {
        Some(e) if e.get("kind").and_then(Value::as_str) == Some("goal") => {
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("scorer".into(), Value::from(i(int(e.get("scorer")))));
            o.insert("own".into(), Value::from(i(int(e.get("own")))));
            Value::Object(o)
        }
        Some(e) => e.clone(),
        None => Value::Null,
    };
    let score = d.get("score");
    json!({
        "teams": from_vehicles(d.get("teams"), local_of, count, Value::from(0)), "goals": from_vehicles(d.get("goals"), local_of, count, Value::from(0)),
        "score": [int(score.and_then(|s| s.get(0))), int(score.and_then(|s| s.get(1)))],
        "phase": d.get("phase").and_then(Value::as_str).unwrap_or(PLAY), "timer": num(d.get("timer")), "lastTouch": i(int(d.get("lastTouch"))),
        "events": int(d.get("events")), "resets": int(d.get("resets")), "over": d.get("over").and_then(Value::as_bool).unwrap_or(false),
        "puck": d.get("puck").cloned().unwrap_or(Value::Null), "elapsed": num(d.get("elapsed")), "suddenDeath": d.get("suddenDeath").and_then(Value::as_bool).unwrap_or(false),
        "event": event,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const ICE: f64 = 28.5;
    /// A lake 460 x 340 ft about (4000, 5000), under the water level, in ground that rises round it.
    pub fn lake(x: f64, z: f64) -> f64 {
        if (x - 4000.0).abs() < 230.0 && (z - 5000.0).abs() < 170.0 {
            18.0
        } else {
            60.0
        }
    }
    fn post(x: f64, z: f64) -> RinkBox {
        RinkBox { model_name: String::new(), box_type: 0, position_ft: Some([x, 28.0, z]), ..Default::default() }
    }
    pub fn boxes() -> Vec<RinkBox> {
        vec![
            RinkBox { model_name: "HPUCK.BIN".into(), box_type: 0, sit_index: Some(9), position_ft: Some([4000.0, 22.0, 5000.0]), psi: Some(0.2), bounds: Some(Bounds { min: [-12.0, -4.0, -12.0], max: [12.0, 4.0, 12.0] }) },
            RinkBox { model_name: "HPOST3.BIN".into(), box_type: 7, sit_index: Some(3), position_ft: Some([3840.0, 38.0, 5000.0]), psi: None, bounds: Some(Bounds { min: [-37.5, -20.0, -0.8], max: [37.5, 20.0, 0.8] }) },
            RinkBox { model_name: "HPOST3.BIN".into(), box_type: 7, sit_index: Some(4), position_ft: Some([4160.0, 38.0, 5000.0]), psi: None, bounds: Some(Bounds { min: [-37.5, -20.0, -0.8], max: [37.5, 20.0, 0.8] }) },
            post(3840.0, 4971.0),
            post(3840.0, 5029.0),
            post(4160.0, 4971.0),
            post(4160.0, 5029.0),
        ]
    }
    pub fn rink() -> Rink {
        hockey_rink(&boxes(), &lake, Some(ICE)).unwrap()
    }

    // tests/extensions.test.mjs "the rink is read from the level: the goals, their posts' mouths, the ice and the puck"
    #[test]
    fn the_rink_is_read_from_the_level() {
        let r = rink();
        let g: Vec<(u32, Option<i64>, i64, f64)> = r.goals.iter().map(|g| (g.team, g.sit_index, g.along.round() as i64, g.out)).collect();
        assert_eq!(g, [(0, Some(3), -160, -1.0), (1, Some(4), 160, 1.0)]);
        for g in &r.goals {
            assert_eq!(g.mouth.map(f64::round), [-27.0, 27.0]);
        }
        assert_eq!(r.goals[0].top, 58.0);
        assert_eq!(r.puck.start.map(|v| (v * 10.0).round() / 10.0), [4000.0, 32.8, 5000.0]);
        assert_eq!(r.puck.radius, 12.0);
        assert_eq!(r.puck.sit_index, Some(9));
        assert!(hockey_rink(&boxes()[..2], &lake, Some(ICE)).is_none(), "no rink without two goals");
        assert!(hockey_rink(&boxes(), &lake, None).is_none(), "no rink without water");
        // The payload's round trip.
        assert_eq!(Rink::from_value(&r.to_value()).as_ref(), Some(&r));
    }

    // tests/extensions.test.mjs "the boards stand 8 ft inside the shore, cut at the corners, on the ice"
    #[test]
    fn the_boards_stand_inside_the_shore() {
        let r = rink();
        let e = r.extent;
        assert_eq!([e.min_a, e.max_a, e.min_b, e.max_b].map(f64::round), [-222.0, 222.0, -162.0, 162.0]);
        assert_eq!(r.boards.len(), 8);
        for b in &r.boards {
            assert_eq!(b.pos[1], ICE + BOARD_HEIGHT_FT / 2.0);
            assert_eq!(b.size[1], BOARD_HEIGHT_FT);
            let mid = to_local(&r.frame, (b.from[0] + b.to[0]) / 2.0, (b.from[1] + b.to[1]) / 2.0);
            let at = to_local(&r.frame, b.pos[0], b.pos[2]);
            assert!(at.a.hypot(at.b) > mid.a.hypot(mid.b), "outside the line");
        }
        assert!(outside_rink(&r, &[4240.0, 30.0, 5000.0], ESCAPE_FT));
        assert!(!outside_rink(&r, &[4200.0, 30.0, 5000.0], ESCAPE_FT));
        let [x, z] = to_world(&r.frame, 10.0, -20.0);
        let l = to_local(&r.frame, x, z);
        assert_eq!([l.a.round(), l.b.round()], [10.0, -20.0]);
    }

    // tests/extensions.test.mjs "the teams alternate from the player's, and face off on their own half facing the other
    // goal"
    #[test]
    fn teams_alternate_and_face_off_on_their_own_half() {
        assert_eq!(hockey_teams(5, &mut || 0.2), [0, 1, 0, 1, 0]);
        assert_eq!(hockey_teams(4, &mut || 0.8), [1, 0, 1, 0]);
        let r = rink();
        let teams = [0, 1, 0, 1];
        let (red, blue, red2) = (hockey_spot(&r, &teams, 0), hockey_spot(&r, &teams, 1), hockey_spot(&r, &teams, 2));
        assert!(red.pos[0] < 4000.0 && blue.pos[0] > 4000.0);
        assert_eq!(red.pos[1], ICE + 6.0);
        assert!((red.heading - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "red faces +x");
        assert!((blue.heading.abs() - std::f64::consts::FRAC_PI_2).abs() < 1e-9 && blue.heading.sin() < 0.0, "blue faces -x");
        assert_ne!(red.pos, red2.pos);
    }

    // tests/extensions.test.mjs "the Helicopter key sets a truck down at the rink's centre on the ice, facing the other
    // goal, short of a puck still there"
    #[test]
    fn the_helicopter_sets_a_truck_down_at_the_centre() {
        let r = rink();
        let teams = [0, 1];
        let free = hockey_heli_spot(&r, &teams, 0, Some([r.centre[0] + 200.0, ICE, r.centre[1]]));
        assert_eq!(free.pos, [r.centre[0], ICE, r.centre[1]]);
        assert_eq!(free.heading, hockey_spot(&r, &teams, 0).heading);
        let red = hockey_heli_spot(&r, &teams, 0, Some([r.centre[0], ICE, r.centre[1]]));
        let blue = hockey_heli_spot(&r, &teams, 1, Some([r.centre[0], ICE, r.centre[1]]));
        assert!(red.pos[0] < r.centre[0] && blue.pos[0] > r.centre[0], "each on its own side of the puck");
    }

    fn play(h: &mut Hockey, path: &[[f64; 3]]) -> Vec<Option<HockeyAction>> {
        path.iter().map(|&p| hockey_step(h, p, 1.0 / 60.0)).collect()
    }

    // tests/extensions.test.mjs "a goal is the whole puck over the line, between the posts, going out; credited to its
    // team's last toucher"
    #[test]
    fn a_goal_is_the_whole_puck_over_the_line() {
        let r = rink();
        let mut h = create_hockey(&r, &[0, 1, 0, 1], 2.0, 0.0, true);
        h.last_touch = 2;
        play(&mut h, &[[4150.0, 33.0, 5000.0], [4168.0, 33.0, 5000.0]]);
        assert_eq!(h.score, [0, 0], "not the whole puck yet");
        play(&mut h, &[[4173.0, 33.0, 5000.0]]);
        assert_eq!(h.score, [1, 0]);
        assert_eq!(h.goals, [0, 0, 1, 0]);
        assert_eq!(h.event, Some(HockeyEvent::Goal { team: 0, scorer: 2, own: -1 }));
        assert_eq!(h.phase, GOAL);
        let steps = (CELEBRATE_S * 60.0).ceil() as usize + 1;
        let actions = play(&mut h, &vec![[4100.0, 33.0, 5000.0]; steps]);
        assert_eq!(*actions.last().unwrap(), Some(HockeyAction::Reset));
        assert!(hockey_held(&h));
        play(&mut h, &vec![[4000.0, 33.0, 5000.0]; (FACEOFF_HOLD_S * 60.0).ceil() as usize + 1]);
        assert_eq!(h.phase, PLAY);
        // An own goal: blue's truck 1 pushes the puck into blue's own goal.
        h.last_touch = 1;
        play(&mut h, &[[4150.0, 33.0, 5000.0], [4175.0, 33.0, 5000.0]]);
        assert_eq!(h.score, [2, 0]);
        assert_eq!(h.event, Some(HockeyEvent::Goal { team: 0, scorer: -1, own: 1 }));
        assert_eq!(h.goals, [0, 0, 1, 0], "an own goal counts for the team only");
        let end = play(&mut h, &vec![[4100.0, 33.0, 5000.0]; steps]);
        assert_eq!(*end.last().unwrap(), Some(HockeyAction::Over));
        assert_eq!(hockey_places(&h), [2, 3, 1, 4]);
    }

    // tests/extensions.test.mjs "no goal wide of the posts, over the frame, or coming in from behind; a puck out of the
    // rink is faced off"
    #[test]
    fn no_goal_wide_over_or_from_behind() {
        let r = rink();
        let mut h = create_hockey(&r, &[0, 1], 3.0, 0.0, true);
        play(&mut h, &[[4150.0, 33.0, 5040.0], [4175.0, 33.0, 5040.0]]);
        play(&mut h, &[[4150.0, 70.0, 5000.0], [4175.0, 70.0, 5000.0]]);
        play(&mut h, &[[4185.0, 33.0, 5000.0], [4165.0, 33.0, 5000.0], [4150.0, 33.0, 5000.0]]);
        assert_eq!(h.score, [0, 0]);
        assert_eq!(play(&mut h, &[[4000.0, ICE - 10.0, 5000.0]])[0], Some(HockeyAction::Reset));
        assert_eq!(h.event, Some(HockeyEvent::Out));
    }

    // tests/extensions.test.mjs "computer trucks: the attack comes on behind the puck and carries it at the goal; wings
    // and the defender wait"
    #[test]
    fn computer_trucks_attack_wing_and_defend() {
        let r = rink();
        let mut h = create_hockey(&r, &[0, 0, 0, 1], 3.0, 0.0, true);
        let puck = [4000.0, 33.0, 5000.0];
        let roles = hockey_roles(&mut h, &[[3990.0, 34.0, 5000.0], [3900.0, 34.0, 4950.0], [3850.0, 34.0, 5000.0], [4100.0, 34.0, 5000.0]], &[false, true, true, true], puck);
        assert_eq!(roles.iter().map(|r| r.0).collect::<Vec<_>>(), [Role::Attack, Role::Wing, Role::Defend, Role::Attack]);
        let mut through = false;
        let (carry, _) = hockey_aim(&r, 0, Role::Attack, [3960.0, 34.0, 5000.0], std::f64::consts::FRAC_PI_2, puck, 1.0, &mut through, &HOCKEY_TUNE);
        assert!(carry[0] > 4100.0 && (carry[2] - 5000.0).abs() < 5.0 && through);
        let (round, _) = hockey_aim(&r, 0, Role::Attack, [4060.0, 34.0, 5010.0], -std::f64::consts::FRAC_PI_2, puck, 1.0, &mut false, &HOCKEY_TUNE);
        assert!(round[0] < 4000.0 && round[2] > 5010.0);
        let (back, _) = hockey_aim(&r, 0, Role::Defend, [3850.0, 34.0, 5000.0], 0.0, [4100.0, 33.0, 5000.0], 1.0, &mut false, &HOCKEY_TUNE);
        assert!((back[0] - 3900.0).abs() < 1.0);
    }

    // tests/extensions.test.mjs "on the rink the trucks take the frozen water as gravel; the rest of the ground is as it
    // was" (the surface; the ground's other parts are the session's, `omc-sim` `extensions::hockey::RinkGround`)
    #[test]
    fn on_the_rink_frozen_water_is_gravel() {
        assert_eq!(rink_surface(FROZEN_SURFACE), RINK_SURFACE);
        assert_eq!(rink_surface(201), 201);
    }

    // tests/net-extension.test.mjs "Hockey's teams, goals and scorer reach another machine in its order, with the puck"
    #[test]
    fn hockey_state_reaches_another_machine_in_its_order() {
        let owner = [3u32, 1, 2];
        let follower = [1u32, 2, 3];
        let state = json!({
            "teams": [0, 1, 1], "goals": [2, 0, 1], "score": [0, 0], "phase": "play", "timer": 0, "lastTouch": -1, "events": 0,
            "event": { "kind": "goal", "team": 0, "scorer": 0, "own": -1 }, "resets": 2, "over": false,
            "puck": { "pos": [1, 2, 3], "vel": [0, 0, 0], "bvel": [0, 0, 0], "rates": [0, 0, 0], "euler": [0, 0, 1] },
        });
        let wire: Value = serde_json::from_str(&hockey_to_wire(&state, &|i| owner[i]).to_string()).unwrap();
        let got = hockey_from_wire(&wire, &|v| follower.iter().position(|&x| x == v), 3);
        assert_eq!(got["teams"], json!([1, 1, 0]), "vehicle 1 and 2 on blue, vehicle 3 on red");
        assert_eq!(got["goals"], json!([0, 1, 2]));
        assert_eq!(got["event"]["scorer"], json!(2));
        assert_eq!(got["event"]["own"], json!(-1));
        assert_eq!(got["resets"], json!(2));
        assert_eq!(got["puck"]["pos"], json!([1, 2, 3]));
    }
}
