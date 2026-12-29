//! Port of OpenMTM2's `src/worker/sim-worker.js`: the race session (`createSession`), which owns every truck, the
//! level's boxes, the race and its rules, and steps them at a fixed step (1/60 s; CP4's 40 ms tick under its rules).
//!
//! The JS session is one closure over many lets; here it is `Session`, its state in fields and its helpers as
//! methods or free functions over the parts they read, in the JS's order. What the port runs: the "omtm2", "mtm2",
//! "mtm1", "cp4", "evo1", "evo2" and "cpr" physics (4x4 Evolution's and CART Precision Racing's with
//! `game/evo-driver.js`, `game/evo-paths.js` and `game/cpr-driver.js`, and those games' roads, mesh grounds, rock
//! faces, trees, object paths, track scripts and AI lines), circuit and summit races, drags and CP4's .CPX rules, the
//! computer drivers of each behaviour, the helicopter, mesh and course grounds, CP4's triangles and surface meshes,
//! remote trucks and CP4 rooms, the GOLD-mode commands, finishing a race and the snapshots.
//!
//! The extension modes join the step at their hooks (`crate::extensions`, `game/extensions/session-loader.js`); a mode
//! whose runtime is not ported yet, and Loose Wheels, are refused at creation with `SessionError::NotPorted` naming the
//! JS, and marked `Hook:` where they would join the step.
//!
//! Departure: on 4x4 Evolution's mesh ground the JS reads each truck's ground below its live height during the step
//! (`meshGround.below(() => state.pos[1] - 1)`); see `step_truck_physics` and `post_step_below` for how the same
//! heights are given here.

use crate::box_pairs::{for_each_box_pair, BoxPairScratch, PairBox};
use crate::cp4_sync::{self, create_cp4_sync, Cp4Sync, Hit, HitHistory, OwnPose};
use crate::course_ground::{create_course_ground, CourseGround};
use crate::course_repair::{advance_repair_autopilot_segment, bridge_broken_joins, repair_course};
use crate::course_torus::{align_course, build_lifted_course, closing_shift, lift_straights, segment_near};
use crate::course_route::{obstacle_ahead, CLOSE_FT, STOPPED_FT_S};
use crate::cpu_control::{cpu_avoid_step, cpu_control_before, cpu_control_step, create_cpu_control_tuned, CpuControl};
use crate::cpu_pace::{
    cpu_pace_factor, cpu_pace_observe, create_cpu_pace_tuned, is_sliding, is_spun, segment_curvature, segment_heading, CpuPace,
    PaceObservation,
};
use crate::cpx_rules::{cpx_mode, cpx_timeout_s, CpxRules};
use crate::cpx_walls::{create_penalties, lost_on_penalties, parallel_order, point_touches, wall_grid, wall_pieces, ParallelRow, Penalties, WallGrid};
use crate::drag_race::{
    self, create_drag, drag_collision, drag_lamps, drag_over, drag_pedals, drag_places, drag_tick, drag_wall_touch,
    mirror_course, past_finish, stage_speed, staging_distance, staged, Drag, DragPhase, DragRules, DragTruck, Dq, PlaceRow,
    CPU_FINISH_COAST_S, TREE_S,
};
use crate::heli_flight::{
    course_look_ahead, course_spot_behind, course_window, create_flight, depart_visual, flight_visual, nearest_course_spot, spot_on_segment,
    step_flight, terrain_clearance, timer_visual, Exit, Flight, HeliVisual, RescuePath, CLEARANCE_FT, CRUISE_FT, RESCUE_BEHIND_FT,
};
use crate::init::{SessionInit, TruckInit};
use crate::mesh_ground::{create_mesh_ground, mesh_obstacles, MeshGround};
use crate::neural_driver::{NeuralPolicy, NEURAL_STEER_LIMIT};
use crate::obstacle_avoid::{box_obstacles, ground_box_walls, Circle, GroundBoxLayers, AVOID};
use crate::racer_recovery::{
    create_racer_recovery, racer_recovering, racer_recovery_before, racer_recovery_step, MissedGate, RacerRecovery,
    RecoveryView, Threat, Verdict,
};
use crate::rumble_ai::{build_rumble_field, create_rumble_driver, rumble_controls, Layers, RumbleDriver, RumbleField};
use crate::sound_model::{CRASH_APART_S, CRASH_MIN_FT_S};
use crate::timing::{create_crossing_log, race_gap, record_crossings, CrossingLog, GapKind};
use crate::cpr_driver::{
    apply_cpr_aids, cpr_aids, cpr_car_figures, cpr_course, create_cpr_driver, create_width_lookup, spin_correction, CprAidLevel, CprCarFigures,
    CprDriveContext, CprDriver, CprLinePoint, CprOther,
};
use crate::evo_driver::{create_evo_driver, evo_ai_line, evo_drive_step, EvoDriver, EvoHuman, EvoTruckView, EvoWeather, EvoWorld};
use crate::evo_paths::{create_evo_path_runner, EvoPathRunner, PathGround};
use crate::{ai_speed, cpr_anchors, loading_bar};
use openphotex_sim::cpr::{self, CprState, CprTruckParams, CprTruckState};
use openphotex_sim::evo::{self, EvoRules, EvoState, EvoTruckParams, EvoTruckState};
use openphotex_sim::cp4::coll_shape::{build_coll_shape, shape_tris, shape_usable, CollShape};
use openphotex_sim::cp4::kf_shape::{build_keyframed_shape, pose_keyframed_shape, KF_TICK};
use openphotex_sim::cp4::modern_ramp::{step_modern_ramps, ModernRampState};
use openphotex_sim::cp4::rules::{cp4_rules, cp4_substeps, is_cp4_rules, CP4_TRIANGLES};
use openphotex_sim::cp4::surface_mesh::{register_surface_boxes, with_surface_meshes, SurfaceMeshGround};
use openphotex_sim::mtm2::truck::dynamics::probe_contacts;
use openphotex_sim::mtm2::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The fixed step of the MTM physics, seconds (`STEP`).
pub const STEP: f64 = 1.0 / 60.0;
/// The most simulated time one tick catches up, seconds (`MAX_CATCH_UP`).
pub const MAX_CATCH_UP: f64 = 0.25;
/// Race time the fast simulation gives the trucks still racing (MONSTER_EXE_ANALYSIS.md 5).
const FAST_SIMULATION_S: f64 = 240.0;
/// A truck's speed, height and turn rate past which its state is taken for broken, ft/s, ft and rad/s.
pub const SANE_SPEED_FT_S: f64 = 2000.0;
pub const SANE_HEIGHT_FT: f64 = 1e5;
pub const SANE_RATE: f64 = 500.0;
/// The least thickness, feet, a level box is given on each axis (see `solid_bounds`).
pub const MIN_BOX_FT: f64 = 0.5;
/// A ground box this near a course segment's edge is on the course's way: never avoided, feet.
const COURSE_ROOM_FT: f64 = 24.0;
/// A computer racer this far under its course line for this long has fallen off the meshes it races on.
const FALL_FT: f64 = 15.0;
const FALL_S: f64 = 3.0;
/// A computer truck that stays within this many feet for this long is stuck.
const NO_HEADWAY_FT: f64 = 12.0;
const NO_HEADWAY_S: f64 = 6.0;
/// A smoothed remote truck eases out its error over this many seconds, and is snapped past this many feet.
pub const REMOTE_BLEND_S: f64 = 0.5;
pub const REMOTE_SNAP_FT: f64 = 100.0;
/// A player's truck lying on its hull on a mesh slower than this for this long is at rest (`resetLying`).
const LYING_FT_S: f64 = 10.0;
const LYING_S: f64 = 0.5;
/// The cells static walls and rock faces are found by, feet.
const WALL_CELL_FT: f64 = 64.0;
/// The cells the frame's box list is found by, feet.
const LIST_CELL_FT: f64 = 256.0;
/// A level of this many inert boxes lists them through the chain (`chainFast`).
const CHAIN_FAST_INERT: usize = 1000;

/// What the session cannot run (yet), or an init it cannot build from.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionError {
    /// A part of OpenMTM2's session this port leaves for later: the JS it would port.
    NotPorted(&'static str),
    /// An init payload the session cannot build from.
    Invalid(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::NotPorted(what) => write!(f, "not ported yet: {what}"),
            SessionError::Invalid(what) => write!(f, "invalid session init: {what}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl From<RangeError> for SessionError {
    fn from(e: RangeError) -> Self {
        SessionError::Invalid(e.0)
    }
}

/// The physics model the race runs (app/settings.js PHYSICS_MODELS). MTM1's is MTM2's step under MTM1's rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsModel {
    /// MTM2's step ("omtm2", "mtm2", "mtm1").
    Mtm2,
    /// Community Patch 4's rules over MTM2's step, on its fixed tick ("cp4").
    Cp4,
    /// 4x4 Evolution's vehicle model (OpenPhotex sim/evo), for every truck ("evo1", "evo2").
    Evo,
    /// CART Precision Racing's model for its cars (OpenPhotex sim/cpr); every other vehicle on MTM2's ("cpr").
    Cpr,
}

impl PhysicsModel {
    /// The model a rules name asks for. Evo's and CPR's names are theirs (`E.isEvoRules`, `Cp.isCprRules`).
    pub fn of_rules(rules: Option<&str>) -> PhysicsModel {
        match rules {
            Some("evo1") | Some("evo2") => PhysicsModel::Evo,
            Some("cpr") => PhysicsModel::Cpr,
            r if is_cp4_rules(r) => PhysicsModel::Cp4,
            _ => PhysicsModel::Mtm2,
        }
    }
}

/// How the computer trucks drive (Advanced, Computer trucks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiBehaviour {
    Omtm2,
    Mtm2,
    Mtm1,
    Evo,
}

/// `solidBounds`: a moving box's model bounds made at least `MIN_BOX_FT` thick on each axis, about the middle.
pub fn solid_bounds(bounds: Option<&ModelBounds>) -> Option<ModelBounds> {
    let b = bounds?;
    let (mut min_, mut max_) = (b.min, b.max);
    for k in 0..3 {
        if max_[k] - min_[k] >= MIN_BOX_FT {
            continue;
        }
        let mid = (min_[k] + max_[k]) / 2.0;
        min_[k] = mid - MIN_BOX_FT / 2.0;
        max_[k] = mid + MIN_BOX_FT / 2.0;
    }
    Some(ModelBounds { min: min_, max: max_ })
}

/// Whether every number in a built course segment is finite.
fn finite_segment(seg: &CourseSegment) -> bool {
    match seg {
        CourseSegment::Straight(s) => {
            s.start.iter().chain(&s.end).all(|v| v.is_finite())
                && [s.dec_point, s.speed, s.speed_limit, s.track_width].iter().all(|v| v.is_finite())
        }
        CourseSegment::Arc(a) => {
            a.centre.iter().all(|v| v.is_finite())
                && [a.entry_angle, a.exit_angle, a.radius, a.dec_point, a.speed, a.bank].iter().all(|v| v.is_finite())
        }
    }
}

/// The built course, or no course when any segment of it is not finite (`usableCourse`).
pub fn usable_course(course: Vec<CourseSegment>) -> Vec<CourseSegment> {
    if course.iter().all(finite_segment) { course } else { Vec::new() }
}

/// Whether a truck's state is one the simulation can go on from: every number finite and none absurd.
pub fn state_is_sane(s: &Mtm2TruckState) -> bool {
    let all = s.pos.iter().chain(&s.bvel).chain(&s.rates).chain(&s.matrix).chain(&s.euler);
    for v in all {
        if !v.is_finite() {
            return false;
        }
    }
    hypot3(s.bvel[0], s.bvel[1], s.bvel[2]) < SANE_SPEED_FT_S
        && s.pos[1].abs() < SANE_HEIGHT_FT
        && hypot3(s.rates[0], s.rates[1], s.rates[2]) < SANE_RATE
}

/// Whether a level box's pose and motion are all finite numbers.
pub fn box_is_sane(b: &SimBox) -> bool {
    b.pos.iter().chain(&b.vel).chain(&b.bvel).chain(&b.rates).chain(&b.matrix).chain(&b.euler).all(|v| v.is_finite())
}

/// Two trucks' world velocities' closing speed along the line between them (ft/s; going apart is negative).
pub fn closing_speed_of(a: &Mtm2TruckState, b: &Mtm2TruckState) -> f64 {
    let wv = |s: &Mtm2TruckState| body_to_world(&s.matrix, &s.bvel);
    let (va, vb) = (wv(a), wv(b));
    let d = [b.pos[0] - a.pos[0], b.pos[1] - a.pos[1], b.pos[2] - a.pos[2]];
    let n = {
        let n = hypot3(d[0], d[1], d[2]);
        if n == 0.0 || n.is_nan() { 1.0 } else { n }
    };
    ((va[0] - vb[0]) * d[0] + (va[1] - vb[1]) * d[1] + (va[2] - vb[2]) * d[2]) / n
}

/// The wall-clock origin (ms) of the next tick: wall time past `MAX_CATCH_UP` that the simulation has fallen behind
/// is dropped, so a stall never fast-forwards the race.
pub fn catch_up_origin(origin_ms: f64, t_ms: f64, sim_seconds: f64) -> f64 {
    let behind = (t_ms - origin_ms) / 1000.0 - sim_seconds;
    if behind > MAX_CATCH_UP { origin_ms + (behind - MAX_CATCH_UP) * 1000.0 } else { origin_ms }
}

/// A top-crush car's crush as a share of the most it can be: the roof stops 0.25 ft over the body (14.27.5).
pub fn crush_share(car: &SimTopCrush) -> f64 {
    let most = 1.0 - (car.body.height + 0.25) / car.cab.height;
    if most > 0.0 { max(0.0, min(1.0, car.crush / most)) } else { 0.0 }
}

/// Spin Correction's turn (CPR_PHYSICS.md 14.3): a new heading, the world velocity kept.
fn turn_keeping_velocity(state: &mut Mtm2TruckState, heading: f64) {
    let v = body_to_world(&state.matrix, &state.bvel);
    state.euler[2] = heading;
    euler_to_matrix(state.euler[0], state.euler[1], state.euler[2], &mut state.matrix);
    state.bvel = world_to_body(&state.matrix, &v);
}

/// The index of the course straight a truck at `pos` heading `heading` is on: the nearest one that runs its way.
fn nearest_straight(course: &[CourseSegment], pos: &[f64; 3], heading: f64) -> usize {
    let (mut best, mut best_distance) = (0, f64::INFINITY);
    for (i, seg) in course.iter().enumerate() {
        let CourseSegment::Straight(s) = seg else { continue };
        let (dx, dz) = (s.end[0] - s.start[0], s.end[2] - s.start[2]);
        if heading.sin() * dx + heading.cos() * dz <= 0.0 {
            continue;
        }
        let l2 = {
            let l = dx * dx + dz * dz;
            if l == 0.0 || l.is_nan() { 1.0 } else { l }
        };
        let t = max(0.0, min(1.0, ((pos[0] - s.start[0]) * dx + (pos[2] - s.start[2]) * dz) / l2));
        let distance = hypot2(pos[0] - (s.start[0] + dx * t), pos[2] - (s.start[2] + dz * t));
        if distance < best_distance {
            best_distance = distance;
            best = i;
        }
    }
    best
}


/// Where the course goes from a segment: the end of a straight, the exit of an arc.
fn segment_aim(seg: Option<&CourseSegment>) -> Option<[f64; 3]> {
    match seg? {
        CourseSegment::Straight(s) => Some(s.end),
        CourseSegment::Arc(a) => Some([a.centre[0] + a.exit_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.exit_angle.cos() * a.radius]),
    }
}

// ---- The ground ----

/// The session's ground: the terrain with its surfaces, and CP4's surface meshes over it when the level has any
/// (`C4.withSurfaceMeshes`, which the JS sets on the ground in place), or CPR's road layer over it (OpenPhotex
/// world/road.ts `createRoadGround`).
///
/// `EvoMesh` is 4x4 Evolution's rocks and decks (`meshGround`): the session's ground is the terrain under them (its
/// `base`), and each truck's own is `below` its height (`Session::own_ground`), as the JS's `meshGround.below`. The JS
/// keeps the terrain ground and the mesh ground over it apart; here the mesh ground holds the terrain, once.
#[derive(Debug, Clone)]
pub enum Ground {
    Terrain(TerrainGround),
    Meshes(SurfaceMeshGround<TerrainGround>),
    Road(RoadGround<TerrainGround>),
    EvoMesh(RoadGround<TerrainGround>),
}

impl Ground {
    pub fn terrain_ground(&self) -> &TerrainGround {
        match self {
            Ground::Terrain(g) => g,
            Ground::Meshes(g) => &g.base,
            Ground::Road(g) | Ground::EvoMesh(g) => &g.base,
        }
    }
    pub fn terrain_ground_mut(&mut self) -> &mut TerrainGround {
        match self {
            Ground::Terrain(g) => g,
            Ground::Meshes(g) => &mut g.base,
            Ground::Road(g) | Ground::EvoMesh(g) => &mut g.base,
        }
    }
    fn inner(&self) -> &dyn Mtm2Ground {
        match self {
            Ground::Terrain(g) => g,
            Ground::Meshes(g) => g,
            Ground::Road(g) => g,
            Ground::EvoMesh(g) => &g.base,
        }
    }
    /// CP4's surface meshes over the terrain, where the level has any.
    pub fn surface_boxes(&self) -> Option<&[SimBox]> {
        match self {
            Ground::Meshes(g) => Some(&g.boxes),
            _ => None,
        }
    }
    /// 4x4 Evolution's mesh ground, where the level has one.
    pub fn evo_mesh(&self) -> Option<&RoadGround<TerrainGround>> {
        match self {
            Ground::EvoMesh(g) => Some(g),
            _ => None,
        }
    }
}

impl Mtm2Ground for Ground {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.inner().height(x, z)
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        self.inner().normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.inner().surface(x, y, z)
    }
    fn tire_surface(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        self.inner().tire_surface(x, y, z)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.inner().water_level_ft()
    }
    fn water_level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.inner().water_level_at(x, z)
    }
    fn weather(&self) -> i32 {
        self.inner().weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.inner().ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.inner().rules()
    }
    fn world_ft(&self) -> Option<f64> {
        self.inner().world_ft()
    }
}

/// How far over a course point (or a carried truck) a mesh surface may be and still be where the helicopter sets a truck
/// down, feet:
/// OpenMTM2's spawn rule (spawn_ground.rs `REF_ABOVE_FT`). A converted track's course runs under its jumps and its
/// heightfield lies far under the ground models (mcm1conversion's Sky Lane: the course up to 25 ft under the mesh, the
/// heightfield 20 ft), and at 6 ft the helicopter carried computer trucks through the hills and set them down inside
/// the ground, where they stuck or fell to the heightfield (OMC, user 2026-12-18; docs/OPENMTM2_BUGS.md). Overpasses
/// keep more clearance than this over a course (CONVERTER_RULES: 18 ft).
pub(crate) const SURFACE_ABOVE_FT: f64 = crate::spawn_ground::REF_ABOVE_FT;
/// How far over a course point the ground may be where the course runs inside it (`World::course_ground`), feet: Sky
/// Lane's course lies up to 26 ft under its jumps.
const BURIED_UP_FT: f64 = 40.0;
/// How far round a course point the meshes must lie over the terrain for it to count as inside the ground, feet.
const COVER_RADIUS_FT: f64 = 48.0;

/// A truck's ground in the air (`heliGround`): on meshes the drivable surface under the course height the helicopter
/// carries it to or under the truck itself, whichever is higher (`carried`, its height as the step starts), and on
/// ground boxes their top, whichever is higher, else the session's ground. The wheels never see it.
struct HeliGround<'a> {
    world: &'a World,
    reference: f64,
    carried: f64,
}

impl Mtm2Ground for HeliGround<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        let w = self.world;
        let base = w.ground.height(x, z);
        let surface = match &w.tri_meshes {
            Some(meshes) => {
                let from = if self.carried.is_finite() { self.reference.max(self.carried) } else { self.reference };
                meshes.surface_below(x, from + SURFACE_ABOVE_FT, z, 400.0, None, |x, z| w.ground.height(x, z)).unwrap_or(base)
            }
            None => base,
        };
        w.heli_ground_height(x, z, surface)
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        self.world.ground.normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        self.world.ground.surface(x, y, z)
    }
    fn tire_surface(&self, x: f64, y: f64, z: f64) -> Option<i32> {
        self.world.ground.tire_surface(x, y, z)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.world.ground.water_level_ft()
    }
    fn water_level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.world.ground.water_level_at(x, z)
    }
    fn weather(&self) -> i32 {
        self.world.ground.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.world.ground.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.world.ground.rules()
    }
    fn world_ft(&self) -> Option<f64> {
        self.world.ground.world_ft()
    }
}

// ---- What the session gives out ----

/// A tire as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TirePose {
    pub angle: f64,
    pub on_ground: bool,
}

/// A pose for drawing (`snapshot`): position (feet), rotation matrix, and per-tire wheel state.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Snapshot {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    pub euler: [f64; 3],
    pub tires: [TirePose; 4],
    pub axles: [(f64, f64); 2],
    pub steer: f64,
    pub rear_steer: f64,
    pub speed: f64,
    pub forward: f64,
    pub gear: i32,
    /// Forward gears: an Evo vehicle's own under Evo physics (its maxGear, past Park, Reverse and Neutral), a CPR
    /// car's six, MTM2's three otherwise.
    pub gears: i32,
    /// Evo physics: the transfer case, 0 2WD, 1 4WD High, 2 4WD Low (None under the other models).
    pub transfer: Option<i32>,
    pub rpm: f64,
    pub throttle: f64,
    pub heli_timer: f64,
    pub bvel: [f64; 3],
    pub rates: [f64; 3],
    pub brake_front: f64,
    pub brake_rear: f64,
    pub course: usize,
    /// The recovery helicopter, when one is flying.
    pub heli: Option<HeliVisual>,
}

fn snapshot(s: &Mtm2TruckState, heli: Option<HeliVisual>) -> Snapshot {
    Snapshot {
        pos: s.pos,
        matrix: s.matrix,
        euler: s.euler,
        tires: s.tires.map(|t| TirePose { angle: t.angle, on_ground: t.on_ground }),
        axles: s.axles.map(|a| (a.articulation, a.travel)),
        steer: s.controls.steer,
        rear_steer: s.controls.rear_steer,
        speed: hypot3(s.bvel[0], s.bvel[1], s.bvel[2]),
        forward: s.bvel[2],
        gear: s.controls.gear,
        gears: 3,
        transfer: None,
        rpm: s.rpm,
        throttle: s.controls.throttle,
        heli_timer: s.heli_timer,
        bvel: s.bvel,
        rates: s.rates,
        brake_front: s.controls.brake_front,
        brake_rear: s.controls.brake_rear,
        course: s.ap.segment,
        heli,
    }
}

/// A truck's pose for drawing, with its model's gearbox (`snapshot` reads `state.forwardGears` and `state.evo`).
fn truck_snapshot(t: &Truck) -> Snapshot {
    let mut snap = snapshot(&t.state, t.heli_visual);
    match &t.model {
        TruckModel::Evo(p) => {
            snap.gears = max(1.0, p.params.evo.spec.max_gear - 3.0) as i32;
            snap.transfer = Some(p.state.transfer);
        }
        TruckModel::Cpr(p) => snap.gears = p.params.cpr.gears.len() as i32,
        TruckModel::Mtm2 => {}
    }
    snap
}

/// A hull-against-hull contact with another truck since the last look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub force: f64,
    pub pos: [f64; 3],
    pub steps: u32,
    /// Bodywork met, not only tires.
    pub hull: bool,
}

/// One truck-against-truck contact episode recorded for ai-lab collision analysis. A bump is a light contact
/// (low peak closing speed); a hit is a hard one. `a` and `b` are truck indices, `end_time - start_time` the episode
/// duration in simulation seconds, and `impulse` the summed contact-force magnitude over its steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruckContactEvent {
    pub a: usize,
    pub b: usize,
    pub start_time: f64,
    pub end_time: f64,
    pub steps: u32,
    pub peak_closing_ft_s: f64,
    pub peak_force: f64,
    pub impulse: f64,
    pub hull: bool,
    pub wheels: bool,
    pub pos: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ActiveTruckContact {
    start_time: f64,
    last_time: f64,
    last_step: u64,
    steps: u32,
    peak_closing_ft_s: f64,
    peak_force: f64,
    impulse: f64,
    hull: bool,
    wheels: bool,
    pos: [f64; 3],
}

/// A level object a truck touched (its sound), the hardest of the reply.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectHit {
    pub sit_index: i64,
    pub force: f64,
    pub offset: [f64; 3],
}

/// What the sound reads of a truck between replies.
#[derive(Debug, Clone, Copy, Default)]
struct TruckSound {
    impact: f64,
    bottoming: f64,
    collide: f64,
    crash: f64,
    hit: Option<ObjectHit>,
    splash: bool,
}

/// A tire as the sound hears it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TireSound {
    pub on_ground: bool,
    pub grip: f64,
    pub force: [f64; 3],
    pub spin: f64,
    pub surface: i32,
    pub lateral: f64,
    pub slip: f64,
    pub v_lat: f64,
    pub rolls: f64,
}

/// What the sound needs from a truck, over the steps since the last look (`soundOf`).
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub weather: i32,
    pub in_water: bool,
    pub vy: f64,
    pub rpm: f64,
    pub throttle: f64,
    pub brake: f64,
    pub gear: i32,
    pub airborne: usize,
    pub forward: f64,
    pub speed: f64,
    pub vx: f64,
    pub bottoming: f64,
    pub collide: f64,
    pub crash: f64,
    pub impact: f64,
    pub hit: Option<ObjectHit>,
    pub clearance: f64,
    pub splash: bool,
    pub tires: [TireSound; 4],
    pub surface: i32,
    pub heli: bool,
    pub heli_teryl: bool,
    pub heli_pos: Option<[f64; 3]>,
}

/// The hull contacts counted for a zone since the last look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Damage {
    pub zone: u32,
    pub steps: u32,
    pub force: f64,
}

/// One truck's part of a reply.
#[derive(Debug, Clone, PartialEq)]
pub struct TruckReply {
    pub previous: Snapshot,
    pub current: Snapshot,
    pub sound: Sound,
    pub damage: Vec<Damage>,
    pub touch: Option<Touch>,
}

/// A moved box's pose for drawing: at its model's origin, and where the reply's last step found it, which it is drawn
/// from as the trucks are from their `previous`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxPose {
    pub sit_index: Option<i64>,
    pub previous_pos: [f64; 3],
    pub previous_matrix: [f64; 9],
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    pub euler: [f64; 3],
}

/// What a truck this machine owns sends (the 0x02 fields, game units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetState {
    pub truck: usize,
    pub pos: [f64; 3],
    pub bvel: [f64; 3],
    pub euler: [f64; 3],
    pub steer: f64,
    pub throttle: f64,
    pub brake_rear: f64,
    pub brake_front: f64,
    pub gear: i32,
    pub auto_shift: bool,
    pub score: f64,
    pub tick: i64,
}

/// A hit this machine's trucks dealt a remote copy (packet 0x27).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetHit {
    pub target: usize,
    pub source: usize,
    pub linear: [f64; 3],
    pub angular: [f64; 3],
}

/// A truck's progress for packet 0x26.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetProgress {
    pub truck: usize,
    pub segments: u32,
    pub total: f64,
}

/// What `advance` replies.
#[derive(Debug, Clone)]
pub struct Advance {
    pub alpha: f64,
    pub time: f64,
    pub steps: u32,
    pub boxes: Vec<BoxPose>,
    pub poses: Vec<TruckReply>,
    pub race: Option<RaceView>,
    pub crush: Vec<f64>,
    pub reversed: bool,
    pub ap_level: u8,
    pub slew: bool,
    pub weather: i32,
    pub net: Option<Vec<NetState>>,
    pub net_hits: Option<Vec<NetHit>>,
    pub net_progress: Option<Vec<NetProgress>>,
    /// The owner's extension state for the room (`modeNet`), on the machine that decides.
    pub mode_net: Option<serde_json::Value>,
    /// The state of the trucks this machine judges in a mode that judges each where it is driven (`modeOwn`: Combat,
    /// Deathmatch), online.
    pub mode_own: Option<serde_json::Value>,
    /// Wheels damage online: the wheels of the trucks this machine judges (`wheelsOwn`), by local index.
    pub wheels_own: Option<serde_json::Value>,
    /// Wheels damage's view (`wheels`): each truck's wheels, the loose ones, the stubs, the log and the dents.
    pub wheels: Option<serde_json::Value>,
    /// Destructible trucks (`parts`): which parts of each are off or hanging, and the loose ones; none when no truck
    /// has any.
    pub parts: Option<crate::truck_parts::PartsView>,
    /// CP4's keyframed models are drawn on the clock they collide on, between its last two ticks as the trucks are
    /// (CP4_EXE_ANALYSIS.md 20.3): seconds; None without any (`keyframeClock`).
    pub keyframe_clock: Option<f64>,
}

/// One truck's row of the race view.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceViewTruck {
    pub place: u32,
    pub penalty_ms: f64,
    pub lost_on_penalties: bool,
    pub dq: Option<Dq>,
    pub dq_line: Option<drag_race::Line>,
    pub rerun: bool,
    pub reaction: Option<f64>,
    pub score: f64,
    pub laps: u32,
    pub lap: u32,
    pub lap_time: f64,
    pub best: f64,
    pub last_lap: f64,
    pub led: u32,
    pub race_time: f64,
    pub finished: bool,
    pub missed: bool,
    pub checkpoint: usize,
    pub out_of_race: bool,
}

/// A drag race's tree.
#[derive(Debug, Clone, PartialEq)]
pub struct DragView {
    pub phase: DragPhase,
    pub phase_time: f64,
    pub lamps: Vec<u32>,
    pub lane: Vec<usize>,
}

/// What the race HUD and the results show (`raceView`).
#[derive(Debug, Clone, PartialEq)]
pub struct RaceView {
    pub started: bool,
    pub countdown: f64,
    pub drag: Option<DragView>,
    pub clock: f64,
    pub penalties: Option<(Vec<f64>, usize)>,
    pub cpx_mode: u8,
    pub tide_ft: Option<f64>,
    pub laps: u32,
    pub over: bool,
    pub gap: Option<(GapKind, f64)>,
    pub summit: Option<(f64, Vec<u32>)>,
    /// The extension mode's public state (its runtime's `view`, with its `mode`), else none.
    pub extension: Option<serde_json::Value>,
    pub trucks: Vec<RaceViewTruck>,
}

// ---- What the session takes ----

/// The keys the player holds (the JS `keys`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Keys {
    pub accelerate: bool,
    pub brake: bool,
    pub left: bool,
    pub right: bool,
    pub shift_up: bool,
    pub shift_down: bool,
    pub drive_mode: bool,
    pub auto_stage: bool,
    pub handbrake: bool,
}

/// Slew mode's movement keys (MONSTER_EXE_ANALYSIS.md 15).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Slew {
    pub truck: Option<usize>,
    pub fast: bool,
    pub forward: f64,
    pub right: f64,
    pub up: f64,
    pub yaw: f64,
    pub roll: f64,
    pub pitch: f64,
}

/// One step's input. `keys` replaces the held keys when given (the JS assigns what it is sent); the one-shot
/// presses (shifts, Drive Mode, the helicopter) are cleared once a step takes them.
#[derive(Debug, Clone, Default)]
pub struct StepInput {
    pub keys: Option<Keys>,
    pub joystick: Option<JoystickInput>,
    /// The gamepad's handbrake (the JS's `joystick.handbrake`), held with the joystick.
    pub joystick_handbrake: bool,
    pub helicopter: bool,
    pub slew: Option<Slew>,
    /// An extension's action or "leave" / "pit". Hook: extensions.
    pub mode_action: Option<String>,
}

// ---- The trucks ----

/// A truck's own autopilot context, where it is not the session's (`t.apCtx`): a drag lane's course, a Parallel
/// race's lane, a lead-in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TruckAp {
    course: CourseRef,
    drag_mode: bool,
}

/// A course the session keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CourseRef {
    Main,
    Mirrored,
    Cpx(usize),
}

/// A computer truck on another course to its own (game/course-route.js).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Route {
    course: usize,
    segment: usize,
    /// The session's `reversed` when the route was taken (the JS copies the context).
    reversed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Headway {
    pos: [f64; 2],
    time: f64,
}

/// A lead-in course (COUR first pass only): driven once to its last segment, then the lane's course for good.
#[derive(Debug, Clone, Copy, PartialEq)]
struct LeadIn {
    length: usize,
    then: CourseRef,
    then_index: i64,
}

/// A smoothed remote truck's error, eased out over `REMOTE_BLEND_S`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Blend {
    dp: [f64; 3],
    de: [f64; 3],
    left: f64,
}

/// What a truck collides with that is not a level box: a ground box made around it, or a static wall.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Near {
    Ground(usize),
    Wall(usize),
}

/// 4x4 Evolution's vehicle model beside a truck's MTM2 params and state: its own params (whose `base` is the
/// truck's `params`), its state, and the state saved with the truck's `safe` one.
#[derive(Debug, Clone)]
pub struct EvoPart {
    pub params: EvoTruckParams,
    pub state: EvoState,
    safe: EvoState,
}

/// CART Precision Racing's car model beside a truck's MTM2 params and state, as `EvoPart`.
#[derive(Debug, Clone)]
pub struct CprPart {
    pub params: CprTruckParams,
    pub state: CprState,
    safe: CprState,
}

/// Which model steps a truck. The JS extends a truck's params and state objects with `evo` or `cpr`; here they stand
/// beside them, and the step joins them (`EvoTruckState { base, evo }`) for the model's step.
#[derive(Debug, Clone)]
pub enum TruckModel {
    Mtm2,
    Evo(Box<EvoPart>),
    Cpr(Box<CprPart>),
}

impl TruckModel {
    pub fn evo(&self) -> Option<&EvoPart> {
        match self {
            TruckModel::Evo(p) => Some(p),
            _ => None,
        }
    }
    pub fn cpr(&self) -> Option<&CprPart> {
        match self {
            TruckModel::Cpr(p) => Some(p),
            _ => None,
        }
    }
}

/// The places the EVO drivers' rubber band reads, looked up twice a second (`t.evoSeen`): the humans' trucks with
/// their line points then (their positions are read live, as the JS keeps a reference to each one's), and the other
/// computer drivers' line points then.
#[derive(Debug, Clone, Default)]
struct EvoSeen {
    at: f64,
    humans: Vec<(usize, usize)>,
    others: Vec<usize>,
}

/// A 4x4 Evolution tree a truck touched (`fallen`, for the drawing): its id, its foot, the truck's way and speed.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeHit {
    pub id: crate::init::TreeId,
    pub pos: [f64; 3],
    pub dir: [f64; 2],
    pub speed: f64,
}

/// One truck of the session.
pub struct Truck {
    pub state: Mtm2TruckState,
    pub params: Mtm2TruckParams,
    /// 4x4 Evolution's or CPR's model, where it steps the truck.
    pub model: TruckModel,
    pub autopilot: bool,
    pub remote: bool,
    pub remote_computer: bool,
    /// The race's view of the truck for the stuck checks (§10.3): the step context's `recovery`.
    pub recovery: RecoveryContext,
    /// Its step context: a human driver, a drag pass, Community Patch 3's AI Speed.
    pub human: bool,
    pub drag_mode: bool,
    pub ai_speed: Option<f64>,
    pub radius: f64,
    pub previous: Snapshot,
    /// Times the truck's state broke and was put back, and times it went round the world.
    pub rescued: u32,
    pub wraps: u32,
    heli_visual: Option<HeliVisual>,
    near: Vec<Near>,
    ground_boxes: Vec<SimBox>,
    on_heli_ground: bool,
    dmg: Vec<Damage>,
    snd: TruckSound,
    touch: Option<Touch>,
    safe: Box<(Mtm2TruckState, Option<HeliVisual>)>,
    since_safe: u32,
    ap: Option<TruckAp>,
    route: Option<Route>,
    probe_in: f64,
    racer_recovery: Option<RacerRecovery>,
    cpu_control: Option<CpuControl>,
    cpu_pace: Option<CpuPace>,
    pace: Option<f64>,
    headway: Option<Headway>,
    fallen_for: f64,
    lying: f64,
    was_sliding: bool,
    was_spun: bool,
    missed_segment: Option<usize>,
    flight: Option<Flight>,
    exit: Option<Exit>,
    rumble: Option<RumbleDriver>,
    lane: usize,
    front_z: f64,
    stage_depth: Option<f64>,
    launch: Option<f64>,
    reaction: Option<f64>,
    drag_done_at: Option<f64>,
    auto_stage: bool,
    ap_level: u8,
    left: bool,
    wall_seen: Option<Vec<[f64; 3]>>,
    lead_in: Option<LeadIn>,
    course_index: i64,
    obstacles: Vec<Circle>,
    /// A 4x4 Evolution vehicle: its handbrake is the game's under Evo physics, the rear brakes locked under MTM's.
    evo_vehicle: bool,
    /// A CPR car under CPR physics (`cprCar`), and its autopilot and the figures it reads (game/cpr-driver.js).
    cpr_car: bool,
    cpr_driver: Option<CprDriver>,
    cpr_figures: Option<CprCarFigures>,
    /// An EVO computer driver (game/evo-driver.js) and what it last looked up.
    evo_driver: Option<EvoDriver>,
    evo_seen: Option<EvoSeen>,
    /// Its hull's footprint for 4x4 Evolution's trees (`t.footprint`): x0, x1, z0, z1.
    footprint: Option<[f64; 4]>,
    last_seq: Option<u16>,
    last_snap: Option<f64>,
    blend: Option<Blend>,
    net_bvel: Option<[f64; 3]>,
}

impl TrafficTruck for Truck {
    fn state(&self) -> &Mtm2TruckState {
        &self.state
    }
    fn params(&self) -> &Mtm2TruckParams {
        &self.params
    }
    fn parts_mut(&mut self) -> (&mut Mtm2TruckState, &Mtm2TruckParams) {
        (&mut self.state, &self.params)
    }
}

impl Truck {
    /// The recovery helicopter drawn for the truck, if one is flying.
    pub fn heli_visual(&self) -> Option<HeliVisual> {
        self.heli_visual
    }

    /// The hardest object contact since the last reply (sim-worker.js `snd.hit`, `noteObjectHit`).
    pub fn object_hit(&self) -> Option<ObjectHit> {
        self.snd.hit
    }

    /// A recovery flight has the truck (`truck.flight`).
    pub fn in_flight(&self) -> bool {
        self.flight.is_some()
    }
}

/// Crash damage (MONSTER_EXE_ANALYSIS.md 10): each step, every hull point in contact (depth of at least -0.25 ft)
/// counts for its zone, with the truck's impact force.
fn note_hull(t: &mut Truck) {
    for j in 0..12 {
        if !(t.state.depths[j] >= -0.25) {
            continue;
        }
        let zone = j as u32 + 1;
        let force = t.state.impact_force;
        match t.dmg.iter_mut().find(|d| d.zone == zone) {
            Some(d) => {
                d.steps += 1;
                d.force = max(d.force, force);
            }
            None => t.dmg.push(Damage { zone, steps: 1, force: max(0.0, force) }),
        }
    }
}

// ---- The session ----

/// A level box's session data besides its `SimBox` (the JS keeps them on the box object).
#[derive(Debug, Clone, Default)]
struct BoxMeta {
    sit_index: Option<i64>,
    has_model: bool,
    draw_offset: Option<[f64; 3]>,
    /// A level box nothing moves (`inert`): no mass, not dynamic, no moving object, on no 4x4 Evolution path.
    inert: bool,
    moving: bool,
    mesh: bool,
    /// Moved by a 4x4 Evolution object path (game/evo-paths.js): the sitIndex of the path's object, and what hangs
    /// from it (`attach`: its offset and turn in the object's frame).
    path_root: Option<i64>,
    attach: Option<crate::init::AttachInit>,
    /// Moved by its path but met by nothing (its class does not collide).
    ghost: bool,
}

/// `listChain`'s memory of a level box (the JS keeps it on the box object).
#[derive(Debug, Clone, Default)]
struct ChainBox {
    seen_at: u32,
    seed_at: u32,
    memo_at: u32,
    memo_listed: bool,
    chain_before: Option<Vec<usize>>,
    list_x: f64,
    list_z: f64,
}

/// The frame's box list through the chain (`chainFast`): see `list_chain`.
#[derive(Debug, Default)]
struct Chain {
    prepared: bool,
    still_cells: Vec<Vec<usize>>,
    live_cells: Vec<Vec<usize>>,
    still_moving: Vec<usize>,
    live: Vec<usize>,
    boxes: Vec<ChainBox>,
    around_query: u32,
    list_step: u32,
    listed_live: Vec<usize>,
    list_any: bool,
}

/// A grid of `LIST_CELL_FT` cells on the world's wrap (`eachListCell`).
#[derive(Debug, Clone, Copy)]
struct ListCells {
    n: i64,
}

impl ListCells {
    /// The cells (on the wrap) the square of half side `reach` about (x, z) covers, in the JS's order.
    fn each(&self, x: f64, z: f64, reach: f64, mut f: impl FnMut(usize) -> bool) {
        let n = self.n;
        let x0 = ((x - reach) / LIST_CELL_FT).floor();
        let x1 = ((x + reach) / LIST_CELL_FT).floor();
        let z0 = ((z - reach) / LIST_CELL_FT).floor();
        let z1 = ((z + reach) / LIST_CELL_FT).floor();
        let nx = min(n as f64, x1 - x0 + 1.0);
        let nz = min(n as f64, z1 - z0 + 1.0);
        if !(nx > 0.0) || !(nz > 0.0) {
            return;
        }
        let (x0, z0) = (x0 as i64, z0 as i64);
        for j in 0..nz as i64 {
            let cz = (((z0 + j) % n) + n) % n;
            for i in 0..nx as i64 {
                if f((cz * n + ((((x0 + i) % n) + n) % n)) as usize) {
                    return;
                }
            }
        }
    }
    fn count(&self) -> usize {
        (self.n * self.n) as usize
    }
}

/// GOLD mode (MONSTER_EXE_ANALYSIS.md 15): slew mode, and every computer truck's autopilot off.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gold {
    pub slew: bool,
    pub cpu_stopped: bool,
}

/// How remote trucks follow their updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemotePolicy {
    /// As the game: controls, velocity and angles from every update, the position snapped at most once a second.
    Legacy,
    /// The error eased out over REMOTE_BLEND_S, snapped past REMOTE_SNAP_FT, stale updates dropped.
    Smooth,
    /// A Community Patch 4 room: played back from a buffer by the senders' ticks (net/cp4-sync.js).
    Cp4,
}

/// 0x27: per truck, when this machine last met it, the hits summed for it and when one was last sent to it.
#[derive(Debug, Clone)]
struct HitNet {
    contact_at: f64,
    sent_at: f64,
    lin: [f64; 3],
    ang: [f64; 3],
    source: Option<usize>,
    pending: Option<Hit>,
    budget: cp4_sync::Budget,
    history: Vec<OwnPose>,
}

/// 0x26: what was last sent for a truck this machine owns.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SentProgress {
    segments: u32,
    total: f64,
    pass_count: u32,
    laps: u32,
}

/// The session's static world: what the trucks drive on and against, read by every step.
pub struct World {
    pub world_cells: usize,
    pub world_ft: f64,
    pub rules: Mtm2Rules,
    pub physics: PhysicsModel,
    /// 4x4 Evolution's rules under its physics (`rules` is their `base`).
    pub evo_rules: Option<EvoRules>,
    /// The CPR Skill Level's aids for the player (Options, Advanced; game/cpr-driver.js `cprAids`).
    pub cpr_player_aids: CprAidLevel,
    /// The trucks' size against their own (`init.truck_scale`; crate::truck_scale).
    pub truck_scale: f64,
    pub ai_behaviour: AiBehaviour,
    pub step: f64,
    pub max_catch_up: f64,
    pub difficulty: i32,
    pub sonic_track: bool,
    pub ground: Ground,
    pub cp4_model: bool,
    ra: Option<(Vec<u16>, Vec<u16>)>,
    ground_box_step_ft: f64,
    ground_box_base_ft: f64,
    walls: Vec<SimBox>,
    /// Each wall's 4x4 Evolution tree id, where it is one (a true id: `if (w.tree)`).
    wall_tree: Vec<Option<crate::init::TreeId>>,
    wall_cp4_tree: Vec<bool>,
    wall_cells: HashMap<i64, Vec<usize>>,
    faces: Vec<SimFace>,
    face_cells: HashMap<i64, Vec<usize>>,
    pub tri_meshes: Option<MeshGround>,
    course_ground: Option<CourseGround>,
    pub course: Vec<CourseSegment>,
    pub routes: Vec<Vec<CourseSegment>>,
    /// Whether the simple torus lift moved any straight of the course or a route.
    pub course_lifted: bool,
    mirrored: Vec<CourseSegment>,
    cpx_courses: Vec<Option<Vec<CourseSegment>>>,
    frame_dt: Option<f64>,
    all_ramps: Vec<SimRamp>,
    mtm2_listing: bool,
    solid_for_all: bool,
    network_drivers: f64,
    list_cells: ListCells,
    chain_fast: bool,
    online: bool,
    /// A track format version 6 (.SI3) world (`init.v6World`): CP4's classic drag AI, and its drag grip, runs there.
    v6_world: bool,
    init_shift_in_auto: bool,
    steering_response: f64,
    steer_curve_mode: i32,
    steer_range: f64,
    steer_expo: f64,
    steer_speed_sens: f64,
    checkpoint_heli: bool,
    heli_response: omc_rules::settings::HeliResponse,
    /// Community Patch 4 beta 0.55's race rules (docs/CP4_EXE_ANALYSIS.md 24 in OpenMTM2).
    cp4_rules_055: crate::init::Cp4Rules055,
    has_extension: bool,
    /// Hockey's rink ground under the trucks (`extensionSessionGround`, hockey.js `rinkGround`).
    rink_ground: bool,
}

impl World {
    pub fn wrap_delta(&self, d: f64) -> f64 {
        wrap_delta(d, self.world_ft)
    }

    /// The top of the ground box (`.RA0`/`.RA1`) at (x, z), or None when the cell has none. The game's cell and edge
    /// rules match `ground_box_height_at`, without its requirement that the box's bottom lie below a point: the
    /// helicopter sets a truck down on top of a ground box even when it is a deck over the terrain.
    fn ground_box_top(&self, x: f64, z: f64) -> Option<f64> {
        let (ra0, ra1) = self.ra.as_ref()?;
        let n = self.world_cells;
        let m = (n - 1) as i32;
        let (xi, zi) = (to_int32(x * 256.0), to_int32(z * 256.0));
        let (mut col, mut row) = ((xi >> 13) & m, (zi >> 13) & m);
        let at = |r: i32, c: i32| f64::from(ra1[r as usize * n + c as usize]);
        if col.wrapping_shl(13) == xi {
            let west = (col - 1) & m;
            if at(row, col) < at(row, west) {
                col = west;
            }
        }
        if row.wrapping_shl(13) == zi {
            let north = (row - 1) & m;
            if at(row, col) < at(north, col) {
                row = north;
            }
        }
        let k = row as usize * n + col as usize;
        (ra0[k] != ra1[k]).then(|| self.ground_box_base_ft + f64::from(ra1[k]) * self.ground_box_step_ft)
    }

    /// The ground the helicopter flies over: `base` (terrain or mesh surface) raised to the top of a ground box at
    /// (x, z) when one is there and higher.
    fn heli_ground_height(&self, x: f64, z: f64, base: f64) -> f64 {
        self.ground_box_top(x, z).map_or(base, |top| base.max(top))
    }

    /// Whether the helicopter's flight ground differs from the session's ground (meshes or ground boxes).
    fn has_heli_ground(&self) -> bool {
        self.tri_meshes.is_some() || self.ra.is_some()
    }

    /// The ground the autopilot and its course read (game/course-ground.js): on a track built of meshes the drivable
    /// surface at the course's own height, elsewhere the ground's height with this frame's ramps.
    pub fn ap_height(&self, x: f64, z: f64) -> f64 {
        match (&self.course_ground, &self.tri_meshes) {
            (Some(cg), Some(m)) => {
                let g = &self.ground;
                cg.height(x, z, |d| self.wrap_delta(d), |x, y, z, depth| m.surface_below(x, y, z, depth, None, |x, z| g.height(x, z)), |x, z| g.height(x, z))
            }
            _ => self.ground.height(x, z),
        }
    }

    /// The drivable surface under (x, y, z) on the meshes, `depth` down, or None (no meshes, or nothing there).
    fn surface_below(&self, x: f64, y: f64, z: f64, depth: f64) -> Option<f64> {
        let g = &self.ground;
        self.tri_meshes.as_ref()?.surface_below(x, y, z, depth, None, |x, z| g.height(x, z))
    }

    /// Where the helicopter sets a truck down (`courseGround`): on meshes the surface at the course's height there, up to
    /// `SURFACE_ABOVE_FT` over it (6 ft in OpenMTM2; the computer trucks' course height, `CourseGround`, keeps 6).
    /// Where the course runs inside the ground (a converted track's course under a jump), with only the bare terrain
    /// under it and the meshes over the terrain all round (`mesh_covers_round`: the ground is the meshes, not a bridge
    /// over a road), the lowest mesh face over it within `BURIED_UP_FT` (OMC, user 2026-12-18).
    fn course_ground(&self, x: f64, z: f64, y: f64) -> f64 {
        let terrain = self.ground.height(x, z);
        let found = if y.is_finite() { self.surface_below(x, y + SURFACE_ABOVE_FT, z, 80.0 + SURFACE_ABOVE_FT) } else { None };
        match found {
            Some(h) if h > terrain + 0.01 => h,
            _ if y.is_finite() && self.tri_meshes.is_some() => {
                let from = y + SURFACE_ABOVE_FT;
                self.lowest_face_above(x, z, from, BURIED_UP_FT).filter(|_| self.mesh_covers_round(x, z)).or(found).unwrap_or(terrain)
            }
            _ => found.unwrap_or(terrain),
        }
    }

    /// The lowest mesh face over `from` at (x, z), within `up` feet (none: no face, only the terrain).
    fn lowest_face_above(&self, x: f64, z: f64, from: f64, up: f64) -> Option<f64> {
        let terrain = |x: f64, z: f64| self.ground.height(x, z);
        let mut top = from + up;
        let mut lowest = None;
        // Each face found from `top` down to `from`, then from just under it, until none is left.
        for _ in 0..8 {
            let Some(h) = self.surface_below(x, top, z, top - from).filter(|&h| h > from && h > terrain(x, z) + 0.01) else { break };
            lowest = Some(h);
            top = h - 0.05;
            if top <= from {
                break;
            }
        }
        lowest
    }

    /// Whether the meshes lie over the terrain all round (x, z) (`COVER_RADIUS_FT`, eight ways): the ground there is the
    /// meshes (a converted track's whole ground) rather than a deck over the terrain.
    fn mesh_covers_round(&self, x: f64, z: f64) -> bool {
        (0..8).all(|k| {
            let a = k as f64 * std::f64::consts::FRAC_PI_4;
            let (px, pz) = (x + a.sin() * COVER_RADIUS_FT, z + a.cos() * COVER_RADIUS_FT);
            let t = self.ground.height(px, pz);
            self.surface_below(px, t + BURIED_UP_FT, pz, BURIED_UP_FT).is_some_and(|h| h > t + 0.5)
        })
    }

    /// What the helicopter clears in the air (`flightGround`).
    fn flight_ground(&self, x: f64, z: f64, y: f64) -> f64 {
        (if y.is_finite() { self.surface_below(x, y, z, 400.0) } else { None }).unwrap_or_else(|| self.ground.height(x, z))
    }

    fn course_of(&self, c: CourseRef) -> &[CourseSegment] {
        match c {
            CourseRef::Main => &self.course,
            CourseRef::Mirrored => &self.mirrored,
            CourseRef::Cpx(i) => self.cpx_courses.get(i).and_then(|c| c.as_deref()).unwrap_or(&self.course),
        }
    }

    fn cells_around(cells: &HashMap<i64, Vec<usize>>, world_ft: f64, x: f64, z: f64, r: f64, out: &mut Vec<usize>) {
        // A position that is not a number, or is far off the world, has none (and must not be walked cell by cell).
        if cells.is_empty() || !(x.abs() < 1e6) || !(z.abs() < 1e6) {
            return;
        }
        let start = out.len();
        let n = (world_ft / WALL_CELL_FT) as i64;
        let in_world = |c: i64| ((c % n) + n) % n;
        let (x0, x1) = (((x - r) / WALL_CELL_FT).floor() as i64, ((x + r) / WALL_CELL_FT).floor() as i64);
        let (z0, z1) = (((z - r) / WALL_CELL_FT).floor() as i64, ((z + r) / WALL_CELL_FT).floor() as i64);
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                if let Some(list) = cells.get(&(in_world(cx) * 65536 + in_world(cz))) {
                    for &w in list {
                        if !out[start..].contains(&w) {
                            out.push(w);
                        }
                    }
                }
            }
        }
    }

    /// The walls a truck of radius `r` at (x, z) may touch, each once, onto `out` (`wallsAround`).
    fn walls_around(&self, x: f64, z: f64, r: f64, out: &mut Vec<usize>) {
        World::cells_around(&self.wall_cells, self.world_ft, x, z, r, out)
    }

    /// The rock faces a truck of radius `r` at (x, z) may touch, each once (`facesAround`).
    fn faces_around(&self, x: f64, z: f64, r: f64, out: &mut Vec<usize>) {
        World::cells_around(&self.face_cells, self.world_ft, x, z, r, out)
    }
}

#[inline(always)]
fn wrap_delta_fast(d: f64, wf: f64) -> f64 {
    let half = wf * 0.5;
    let x = d + half;
    let w = if x >= 0.0 && x < wf {
        x
    } else if x < 0.0 && x > -wf {
        x + wf
    } else if x >= wf && x < 2.0 * wf {
        x - wf
    } else {
        x % wf
    };
    let w = if w < 0.0 { w + wf } else { w };
    w - half
}

#[derive(Clone, Copy, Default)]
struct NeuralTokenStatic {
    dist: f64,
    heading: f64,
    speed_n: f64,
    curv_n: f64,
    width_n: f64,
    h: f64,
    is_arc: f64,
    bank_n: f64,
}

struct NeuralStaticSegment {
    total: f64,
    tokens: [NeuralTokenStatic; 64],
    sig20: [f64; 20],
}

fn neural_static_segment(course: &[CourseSegment], w: &World, wf: f64, start_seg: usize) -> NeuralStaticSegment {
    const COURSE_SAMPLES: usize = 64;
    let ncourse = course.len();
    let span = |seg: &CourseSegment| -> f64 {
        match seg {
            CourseSegment::Straight(st) => {
                let (dx, dy, dz) = (st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
                (dx * dx + dy * dy + dz * dz).sqrt().max(1e-3)
            }
            CourseSegment::Arc(a) => (a.radius * crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle).abs()).max(1e-3),
        }
    };
    let wrap_coord = |v: f64| -> f64 { v.rem_euclid(wf) };
    let c = |v: f64, lim: f64| -> f64 { v.clamp(-lim, lim) };
    let mut rel_lens = Vec::with_capacity(ncourse);
    let mut total = 0.0;
    for k in 0..ncourse {
        let idx = (start_seg + k) % ncourse;
        let len = span(&course[idx]);
        rel_lens.push((idx, total, len));
        total += len;
    }
    let mut tokens = [NeuralTokenStatic::default(); COURSE_SAMPLES];
    let mut cursor = 0usize;
    for k in 0..COURSE_SAMPLES {
        let dist = total * (k as f64 / COURSE_SAMPLES as f64);
        while cursor + 1 < rel_lens.len() && rel_lens[cursor].1 + rel_lens[cursor].2 <= dist { cursor += 1; }
        let (idx, cum, len) = rel_lens[cursor];
        let u = ((dist - cum) / len).clamp(0.0, 1.0);
        let seg = &course[idx];
        let (wx, wz, heading, speed, curv, width, bank, is_arc) = match seg {
            CourseSegment::Straight(st) => {
                let (dx, _dy, dz) = (st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
                (st.start[0] + dx * u, st.start[2] + dz * u, dx.atan2(dz), st.speed, 0.0, st.track_width, 0.0, 0.0)
            }
            CourseSegment::Arc(a) => {
                let ang = a.entry_angle + crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) * u;
                let sign = if crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) >= 0.0 { 1.0 } else { -1.0 };
                let heading = ang + sign * std::f64::consts::FRAC_PI_2;
                (a.centre[0] + ang.sin() * a.radius, a.centre[2] + ang.cos() * a.radius, heading, a.speed, sign / a.radius.max(1e-3), 16.0, a.bank, 1.0)
            }
        };
        let h = w.ap_height(wrap_coord(wx), wrap_coord(wz));
        tokens[k] = NeuralTokenStatic {
            dist: c(dist / total.max(1e-3), 1.0),
            heading,
            speed_n: c(speed / 150.0, 2.0),
            curv_n: c(curv * 50.0, 2.5),
            width_n: c(width / 32.0, 2.0),
            h,
            is_arc,
            bank_n: c(bank / 1.5, 1.5),
        };
    }
    let (mut sw, mut ssp, mut ssp2, mut scub, mut swd, mut sb, mut sb2, mut sh, mut sh2) = (0.0f64,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0);
    let (mut mxsp, mut mnsp, mut mxcu, mut mnwd, mut mxwd, mut mxb) = (f64::NEG_INFINITY,f64::INFINITY,0.0f64,1e9f64,-1e9f64,0.0f64);
    let mut total_curve_len = 0.0;
    for seg in course.iter() {
        let len = span(seg);
        let wt = len / total.max(1e-6);
        let (speed, curv, width, bank, _is_arc, hx, hz) = match seg {
            CourseSegment::Straight(st) => (st.speed, 0.0, st.track_width, 0.0, 0.0, (st.start[0]+st.end[0])*0.5, (st.start[2]+st.end[2])*0.5),
            CourseSegment::Arc(a) => {
                let sign = if crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) >= 0.0 { 1.0 } else { -1.0 };
                let mid = a.entry_angle + 0.5 * crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
                (a.speed, sign / a.radius.max(1e-3), 16.0, a.bank, 1.0, a.centre[0] + mid.sin()*a.radius, a.centre[2] + mid.cos()*a.radius)
            }
        };
        let spn = (speed / 150.0).clamp(-2.0, 2.0);
        let cun = (curv * 50.0).clamp(-2.5, 2.5);
        let wn = width / 32.0;
        let bn = (bank / 1.5).clamp(-1.5, 1.5);
        let hh = w.ap_height(wrap_coord(hx), wrap_coord(hz)) / 40.0;
        sw += wt; ssp += spn * wt; ssp2 += spn * spn * wt; mxsp = mxsp.max(spn); mnsp = mnsp.min(spn);
        scub += cun * wt; mxcu = mxcu.max(cun.abs());
        swd += wn * wt; mnwd = mnwd.min(wn); mxwd = mxwd.max(wn);
        sb += bn * wt; sb2 += bn * bn * wt; mxb = mxb.max(bn.abs());
        sh += hh * wt; sh2 += hh * hh * wt;
        total_curve_len += curv.abs() * len;
    }
    let mean_sp = ssp / sw.max(1e-9);
    let std_sp = (ssp2 / sw.max(1e-9) - mean_sp * mean_sp).max(0.0).sqrt();
    let mean_cu = scub / sw.max(1e-9);
    let mean_w = swd / sw.max(1e-9);
    let mean_h = sh / sw.max(1e-9);
    let std_h = (sh2 / sw.max(1e-9) - mean_h * mean_h).max(0.0).sqrt();
    let mean_b = sb / sw.max(1e-9);
    let std_b = (sb2 / sw.max(1e-9) - mean_b * mean_b).max(0.0).sqrt();
    let arc_w = course.iter().zip(course.iter().map(|s| span(s))).filter(|(sg,_)| matches!(sg, CourseSegment::Arc(_))).map(|(_,l)| l).sum::<f64>() / total.max(1e-6);
    let sig20 = [
        c(total / 10000.0, 5.0), c(ncourse as f64 / 120.0, 3.0),
        c(mean_sp, 2.0), c(std_sp, 2.0), c(mxsp, 2.0), c(mnsp, 2.0),
        c(mean_cu, 2.5), c(mxcu, 2.5), c(total_curve_len / 20.0, 3.0),
        c(mean_w, 2.0), c(mnwd, 2.0), c(mxwd, 2.0),
        0.0, c(std_h, 2.0), 0.0, 0.0,
        c(arc_w, 1.0), c(mean_b, 1.5), c(std_b, 1.5), c(mxb, 1.5),
    ];
    NeuralStaticSegment { total, tokens, sig20 }
}
/// One race session.
pub struct Session {
    pub world: World,
    pub trucks: Vec<Truck>,
    pub race: Option<Race>,
    pub drag: Option<Drag>,
    /// ai-lab neural-network driver for all computer trucks, when set.
    ai_neural: Option<NeuralPolicy>,
    ai_neural_mask: Vec<bool>,
    /// Optional per-truck neural policies for mixed-policy races (overrides `ai_neural` when non-empty).
    ai_neural_trucks: Vec<Option<NeuralPolicy>>,
    /// Truck-truck contact episode telemetry (off by default; ai-lab turns it on).
    contact_record: bool,
    contact_active: HashMap<usize, ActiveTruckContact>,
    contact_events: Vec<TruckContactEvent>,
    ai_neural_teacher: bool,
    teacher_controls: Vec<Option<[f64; 2]>>,
    /// Exact neural feature vector used by the policy in the last step of each truck (for policy-teacher labels).
    neural_last_features: Vec<Option<Vec<f64>>>,
    /// Store `neural_last_features` only for training collection, not ordinary racing/evaluation.
    neural_record_features: bool,
    /// Static per-start-segment course token/signature cache (non-lifted courses).
    neural_static: std::cell::RefCell<Vec<Option<Arc<NeuralStaticSegment>>>>,
    pub level_boxes: Vec<SimBox>,
    box_meta: Vec<BoxMeta>,
    /// Moving objects: their boxes and SIT velocities (MTM2_PHYSICS.md 14.18).
    moving_objects: Vec<(usize, [f64; 3])>,
    /// A 4x4 Evolution world (`init.evo_world`): its moving objects ride the solid scenery under them (the walls: FM109's
    /// bridge deck) as well as the ground.
    evo_world: bool,
    pub crush_cars: Vec<SimTopCrush>,
    crush_edges: EdgeState,
    pub rumble_field: Option<RumbleField>,
    pub gold: Gold,
    reversed: bool,
    time: f64,
    started: bool,
    keys: Keys,
    keep_previous: bool,
    pending_action: Option<String>,
    carried: (bool, bool, bool, bool),
    // The race's own.
    cpx_rules: Option<CpxRules>,
    cpx_mode: u8,
    parallel: bool,
    cpx_walls: Option<WallGrid>,
    penalties: Option<Penalties>,
    cpx_timeout: Option<f64>,
    // 4x4 Evolution 2's object paths and the track's script (game/evo-paths.js); the script's Message() lines and the
    // trees touched since the last look.
    path_runs: Vec<PathRun>,
    script: Option<Script>,
    script_messages: Vec<String>,
    fallen: Vec<TreeHit>,
    first_finish_at: Option<f64>,
    penalty_events: Vec<(f64, usize, f64)>,
    tide: Option<Tide>,
    tide_substeps: u32,
    tide_calls: u32,
    /// CP4 beta 0.55's modern ramps (CP4_EXE_ANALYSIS.md 25.2): what each truck's ramps remember, empty on a level with
    /// none, and the steps of the tick so far (they run once a physics tick).
    modern_ramps: Vec<ModernRampState>,
    modern_calls: u32,
    /// CP4 beta 0.54 hotfix 2's keyframed shapes (CP4_EXE_ANALYSIS.md 20.3): whether any model asked for one (the JS's
    /// `kfShapes.size`), the shapes built, the 16.16 clock they are posed at (0 at the start and a saved race's load, one
    /// tick more before each physics tick while the race runs), the steps of the tick so far, and the simulated time
    /// the last whole tick ended (for the drawn pose, `Advance::keyframe_clock`).
    kf_any: bool,
    kf_shapes: Vec<Arc<CollShape>>,
    /// The indices in `init.boxes` of the boxes registered as CP4 surface boxes (.SRF models), in their order
    /// (sim-worker.js `surfaceBoxSources`).
    surface_box_sources: Vec<usize>,
    kf_clock: f64,
    kf_calls: u32,
    kf_tick_end: f64,
    crossings: CrossingLog,
    laps_led: Vec<u32>,
    /// Each truck's missed checkpoint as the session holds it (`miss_hold`): acted on only once it stands.
    miss_holds: Vec<crate::miss_hold::MissHold>,
    // The frame's box list.
    listed: Vec<usize>,
    list_grid: Vec<Vec<usize>>,
    chain: Chain,
    stirring: Vec<usize>,
    before: Vec<f64>,
    dirty: Vec<usize>,
    dirty_flag: Vec<bool>,
    /// Each level box's pose before the last step (its centre): what a reply's `previous_pos` is made of.
    box_before: Vec<([f64; 3], [f64; 9])>,
    pair_met: HashMap<usize, u64>,
    pair_step: u64,
    obstacle_grid: Option<ObstacleGrid>,
    box_safe: Vec<BoxSafe>,
    box_pairs: BoxPairScratch,
    heli_calls: u32,
    // Multiplayer.
    remote_policy: RemotePolicy,
    cp4_sync: Option<Cp4Sync>,
    wall_now: f64,
    wall_dt: f64,
    hit_net: Vec<HitNet>,
    sent_progress: Vec<Option<SentProgress>>,
    last_net_tick: Option<i64>,
    // Scratch.
    scratch_walls: Vec<usize>,
    scratch_seen: Vec<usize>,
    scratch_near: Vec<usize>,
    scratch_positions: Vec<[f64; 3]>,
    /// The extension mode's runtime (game/extensions/session-loader.js), its room role, the trucks it keeps out of the
    /// race, the hull contacts it is told of after the pairs, and the trucks it held last step (`t.held`).
    extension: Option<Box<dyn crate::extensions::ExtensionRuntime>>,
    net_authority: Option<String>,
    out_of_race: Vec<bool>,
    ext_touches: Vec<(usize, usize)>,
    ext_held: Vec<bool>,
    scratch_grounds: Vec<(usize, Near)>,
    /// Loose Wheels' runtime, a mutator beside any mode (`createMutatorSession`), and the loose boxes the runtimes throw
    /// (Combat's and Loose Wheels' lost wheels, the JS's `movableBoxes`): listed, stepped and met as the level's are,
    /// after them, the mode's before the mutator's.
    mutator: Option<Box<dyn crate::extensions::ExtensionRuntime>>,
    loose: Vec<LooseBox>,
    /// The loose boxes of every owner in the order they were thrown, the oldest first: they share one cap
    /// (`MOST_LOOSE`, game/loose-cap.js).
    loose_order: std::collections::VecDeque<(u8, u64)>,
    /// The destructible trucks' parts (truck_parts.rs), whose loose ones are in `loose` too, after the mutator's.
    pub(crate) parts: crate::truck_parts::TruckParts,
}

/// A loose box a runtime threw (`extraBoxes`): whose it is, its number, the box, and the pose it goes back to.
struct LooseBox {
    owner: u8,
    id: u64,
    sim: SimBox,
    safe: BoxSafe,
}

/// A 4x4 Evolution object path's run: its runner, its number for the script, its object and what it carries (level
/// box indices, the object first among them as the level lists them).
struct PathRun {
    runner: EvoPathRunner,
    number: Option<f64>,
    root: usize,
    members: Vec<usize>,
}

/// A raised script flag: for some seconds, for one frame, or until cleared.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ScriptFlag {
    Seconds(f64),
    Once,
    Forever,
}

/// A trigger box the script names, turned as the SIT has it.
struct ScriptTriggerBox {
    pos: [f64; 3],
    size: [f64; 3],
    matrix: [f64; 9],
}

/// The track's script as it runs (`stepScript`): its rules, its trigger boxes by name, the flags raised.
struct Script {
    rules: Vec<crate::init::ScriptRule>,
    triggers: HashMap<String, ScriptTriggerBox>,
    flags: HashMap<String, ScriptFlag>,
    last_message: Option<String>,
}

/// How far over its bottom a 4x4 Evolution moving object finds its ground (a deck's edge, a rise onto a bridge).
const MOVER_STEP_FT: f64 = 4.0;

/// The top of a box under (x, z), its first face met going down from `limit`, or None (a box over `limit`, or
/// not under the point).
fn box_top_under(b: &SimBox, x: f64, z: f64, limit: f64) -> Option<f64> {
    let m = &b.matrix;
    // In the box's frame (the transpose of body to world): the point at `limit` and the way down.
    let p = [x - b.pos[0], limit - b.pos[1], z - b.pos[2]];
    let local = |v: [f64; 3]| [m[0] * v[0] + m[3] * v[1] + m[6] * v[2], m[1] * v[0] + m[4] * v[1] + m[7] * v[2], m[2] * v[0] + m[5] * v[1] + m[8] * v[2]];
    let (o, d) = (local(p), local([0.0, -1.0, 0.0]));
    let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
    for a in 0..3 {
        if d[a].abs() < 1e-12 {
            if o[a].abs() > b.half[a] {
                return None;
            }
        } else {
            let (t0, t1) = ((-b.half[a] - o[a]) / d[a], (b.half[a] - o[a]) / d[a]);
            enter = enter.max(t0.min(t1));
            leave = leave.min(t0.max(t1));
        }
    }
    (enter >= 0.0 && enter <= leave).then_some(limit - enter)
}

// sim-worker.js raiseHeliDrop. Cast down from above each solid box once per rescue.
fn raise_heli_drop(pos: &mut [f64; 3], b: &SimBox, world_ft: f64) {
    let dx = wrap_delta(pos[0] - b.pos[0], world_ft);
    let dz = wrap_delta(pos[2] - b.pos[2], world_ft);
    if dx.abs() > b.radius || dz.abs() > b.radius {
        return;
    }
    if let Some(top) = box_top_under(b, b.pos[0] + dx, b.pos[2] + dz, b.pos[1] + b.radius + 1.0) {
        pos[1] = pos[1].max(top);
    }
}

/// OMC rescue clearance. Project obstacles onto the length and width of the swept path.
/// A continuous test catches even a thin wall between two simulation ticks.
struct RescueCorridor {
    centre: [f64; 2],
    along: [f64; 2],
    half: f64,
    pad: f64,
    world: f64,
}

impl RescueCorridor {
    fn new(a: [f64; 3], b: [f64; 3], pad: f64, world: f64) -> Self {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let len = dx.hypot(dz);
        let along = if len > 0.0 { [dx / len, dz / len] } else { [1.0, 0.0] };
        Self { centre: [a[0] + dx * 0.5, a[2] + dz * 0.5], along, half: len * 0.5, pad, world }
    }

    /// Both ends of a solid span must be cleared. Taper the margin near pickup
    /// and release so padding alone never forces a vertical leg at either end.
    fn clear(&self, points: &mut Vec<[f64; 2]>, lo: f64, hi: f64, top: f64) {
        let length = 2.0 * self.half;
        if length == 0.0 {
            points.push([0.5, top + self.pad]);
            return;
        }
        let inset = |gap: f64| {
            let gap = gap.clamp(0.0, length);
            (gap - self.pad).max(length.min(8.0) * 0.25) / length
        };
        let height = top + self.pad;
        points.push([inset(self.half + lo), height]);
        points.push([1.0 - inset(self.half - hi), height]);
    }

    fn include(&self, b: &SimBox, points: &mut Vec<[f64; 2]>) {
        let [x, z] = self.along;
        let dx = wrap_delta(b.pos[0] - self.centre[0], self.world);
        let dz = wrap_delta(b.pos[2] - self.centre[1], self.world);
        let (u, v) = (dx * x + dz * z, dz * x - dx * z);
        let reach = self.half + self.pad;
        if u.abs() > reach + b.radius || v.abs() > self.pad + b.radius {
            return;
        }
        let m = b.matrix;
        let along = std::array::from_fn(|k| x * m[k] + z * m[k + 6]);
        let across = std::array::from_fn(|k| x * m[k + 6] - z * m[k]);
        let up = [m[3], m[4], m[5]];
        let extent = |axis: [f64; 3]| (0..3).map(|k| axis[k].abs() * b.half[k]).sum::<f64>();
        if let Some(shape) = b.shape.as_deref().filter(|s| shape_usable(Some(s))) {
            // A single collision mesh can span several streets. Only count faces over this route.
            for tri in shape_tris(shape).chunks_exact(9) {
                let span = |axis: [f64; 3]| {
                    let project = |i: usize| axis[0] * tri[i] + axis[1] * tri[i + 1] + axis[2] * tri[i + 2];
                    let (a, b, c) = (project(0), project(3), project(6));
                    (a.min(b).min(c), a.max(b).max(c))
                };
                let (lo, hi) = span(across);
                if v + lo > self.pad || v + hi < -self.pad {
                    continue;
                }
                let (lo, hi) = span(along);
                if u + lo <= reach && u + hi >= -reach {
                    self.clear(points, u + lo, u + hi, b.pos[1] + span(up).1);
                }
            }
        } else if u.abs() <= reach + extent(along) && v.abs() <= self.pad + extent(across) {
            self.clear(points, u - extent(along), u + extent(along), b.pos[1] + extent(up));
        }
    }

    fn ground_clearance(&self, w: &World, points: &mut Vec<[f64; 2]>) {
        let [dx, dz] = self.along;
        // Sample the terrain every eight feet. Expand by half a step so no grid cell slips between samples.
        let count = (self.half / 4.0).ceil().max(1.0) as usize;
        let r = self.pad + 4.0;
        let n = w.world_cells as i64;
        for i in 0..=count {
            let d = self.half * (2.0 * i as f64 / count as f64 - 1.0);
            let (x, z) = (self.centre[0] + d * dx, self.centre[1] + d * dz);
            let terrain = w.ground.height(x, z);
            if i > 0 && i < count {
                points.push([i as f64 / count as f64, terrain + terrain_clearance(d + self.half)]);
            }
            if let Some((lo, hi)) = &w.ra {
                let cells = |p: f64| ((p - r) / 32.0).floor() as i64..=((p + r) / 32.0).floor() as i64;
                for row in cells(z) {
                    for col in cells(x) {
                        let k = (row.rem_euclid(n) * n + col.rem_euclid(n)) as usize;
                        if lo[k] != hi[k] {
                            let top = w.ground_box_base_ft + f64::from(hi[k]) * w.ground_box_step_ft;
                            self.clear(points, d - 4.0, d + 4.0, top);
                        }
                    }
                }
            }
        }
    }
}

/// The session's ground as a path follows it (`{ height, normal }` over `ground`).
struct SessionPathGround<'a>(&'a Ground);

impl PathGround for SessionPathGround<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        self.0.height(x, z)
    }
    fn normal(&self, x: f64, z: f64) -> [f64; 3] {
        let mut out = [0.0, 1.0, 0.0];
        self.0.normal(x, z, &mut out);
        out
    }
}

/// JavaScript's `Number(text)` for a script's word: blank is 0, what is no number NaN.
fn js_number(text: &str) -> f64 {
    let t = text.trim();
    if t.is_empty() {
        return 0.0;
    }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(h, 16).map_or(f64::NAN, |v| v as f64);
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') => f64::NAN,
        _ => t.parse::<f64>().unwrap_or(f64::NAN),
    }
}

/// `m v`, row-major.
fn mat_vec(m: &[f64; 9], v: &[f64; 3]) -> [f64; 3] {
    [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
}

/// `a b`, row-major.
fn mat_mul(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    std::array::from_fn(|k| {
        let (r, c) = (k / 3, k % 3);
        a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c]
    })
}

fn u16_layer(bytes: &[u8], sixteen: bool) -> Vec<u16> {
    if sixteen { bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect() } else { bytes.iter().map(|&b| b as u16).collect() }
}

fn cell_key(cx: i64, cz: i64) -> i64 {
    cx * 65536 + cz
}

impl Session {
    /// EVO stores its static bridge slabs with walls, separately from level boxes.
    pub fn evo_static_scenery(&self) -> &[SimBox] {
        if self.evo_world { &self.world.walls } else { &[] }
    }

    /// A session from its init payload (`createSession`).
    pub fn new(init: SessionInit) -> Result<Session, SessionError> {
        // The extension mode's runtime (game/extensions/session-loader.js `createExtensionSession`); every ported mode
        // keeps the track's ground and the model's rules (`extensionSessionGround`, `extensionSimRules`).
        let extension_payload = init.extension.as_ref().filter(|_| init.race.is_some()).filter(|v| !v.is_null()).cloned();
        let mut extension = match &extension_payload {
            Some(p) => Some(crate::extensions::create_extension_session(p, init.trucks.len())?),
            None => None,
        };
        // Loose Wheels (Options, Game): a mutator beside any mode, at its own few hooks (`createMutatorSession`).
        let mutator = crate::extensions::create_mutator_session(init.loose_wheels.0.as_ref(), init.trucks.len());
        // At the size the mode races its trucks (race.js `scaleParts`).
        let part_scale = init.truck_scale.unwrap_or(1.0);
        let part_specs: Vec<_> = init
            .trucks
            .iter()
            .map(|t| {
                let mut parts = t.truck.parts.clone();
                parts.iter_mut().for_each(|p| crate::truck_scale::scale_part(p, part_scale));
                parts
            })
            .collect();
        let crash_damage = init.crash_damage != Some(false);
        let physics = PhysicsModel::of_rules(init.rules.as_deref());
        let ai_neural = init.ai_neural.clone();
        let ai_neural_mask = init.ai_neural_mask.clone().unwrap_or_default();
        let ai_neural_trucks = init.ai_neural_trucks.clone().unwrap_or_default();
        let ai_neural_teacher = init.ai_neural_teacher;
        let ai_behaviour = match init.ai_behaviour.as_deref() {
            Some("mtm2") => AiBehaviour::Mtm2,
            Some("mtm1") => AiBehaviour::Mtm1,
            Some("evo") => AiBehaviour::Evo,
            _ => AiBehaviour::Omtm2,
        };

        // The world: `worldCells` a side (256, or a track format version 6 world's 512), 32 ft each.
        let world_cells = if init.world_cells == Some(512) { 512 } else { 256 };
        let world_ft = world_ft_of(world_cells);
        let mut terrain = match (&init.heights_ft, &init.heights) {
            (Some(h), _) => create_terrain_ft(h.clone(), init.water_level_ft, init.fine_ft.clone(), world_cells)?,
            (None, Some(h)) => create_terrain(h.clone(), init.water_level_ft, 256)?,
            (None, None) => return Err(SessionError::Invalid("no terrain heights".into())),
        };
        if let Some(l) = &init.lakes {
            set_terrain_lakes(&mut terrain, l.tile_map.clone(), l.level_ft.clone())?;
        }
        let surfaces = match (&init.clr, &init.texture_values) {
            (Some(clr), Some(tv)) if !init.dirt_everywhere => Some(create_surface_map(clr.clone(), tv.clone(), world_cells)?),
            _ => None,
        };
        let weather = init.weather.unwrap_or(0);
        let cp4_model = physics == PhysicsModel::Cp4;
        // 4x4 Evolution's rules, whose vehicle model then drives every truck (OpenPhotex evoSim; docs/EVO2_PHYSICS.md),
        // and CART Precision Racing's (sim/cpr), on which its cars drive and every other vehicle on MTM2's.
        let evo_rules = if physics == PhysicsModel::Evo { Some(evo::evo_rules(init.rules.as_deref()).clone()) } else { None };
        let base_rules = match (&evo_rules, physics) {
            (Some(r), _) => r.base.clone(),
            (None, PhysicsModel::Cpr) => cpr::CPR_RULES.clone(),
            _ if cp4_model => cp4_rules(init.cp4_collision.as_deref() == Some("classic")),
            _ => sim_rules(init.rules.as_deref()).clone(),
        };
        // An extension may change the model's handling (Freestyle's Trick physics, `extensionSimRules`).
        let base_rules = crate::extensions::extension_sim_rules(extension_payload.as_ref(), base_rules);
        // A track made for CP4 under the OpenMTM2 physics: MTM2's step with CP4's triangle collision for its placed
        // models and its reading of a tire's surface where the tire touches, and none of CP4's other rules.
        let track_triangles = init.rules.as_deref() == Some("omtm2") && init.cp4_track_triangles && init.collision_soups.is_some();
        // Any other track under the OpenMTM2 physics (race.js `surfaceTriangles`, OpenMTM2's rule): its surface models
        // (static props with a .SRF) collide by their triangles as on a CP4 track, so a loop built of them is driven round
        // (CP4 beta 0.54 hotfix 4, docs/CP4_EXE_ANALYSIS.md 21.2); every other prop keeps the game's box.
        let surface_triangles = init.rules.as_deref() == Some("omtm2")
            && !track_triangles
            && init.surface_triangles
            && init.collision_soups.as_ref().is_some_and(|soups| soups.values().any(|s| s.surface_types.is_some()));
        let rules = if track_triangles || surface_triangles {
            Mtm2Rules { collision_mode: Some(1), triangles: Some(CP4_TRIANGLES), surface_at_point: Some(true), ..base_rules }
        } else {
            base_rules
        };
        // CP4 steps every 40 ms tick once, or in 10 ms substeps online or with `cp4SubstepsOffline`, and catches up at
        // most 160 ms a frame. Every other model steps at 1/60 s.
        let cp4_split = cp4_model && (init.net.is_some() || init.cp4_substeps_offline);
        let (substeps_n, substep_dt) = cp4_substeps(&rules, cp4_split);
        let step = if cp4_model { substep_dt } else { STEP };
        let max_catch_up = if cp4_model { 10484.0 / 65536.0 } else { MAX_CATCH_UP };
        let mut terrain_ground = create_terrain_ground(terrain, surfaces, weather, init.water_level_ft, &rules);

        // Static scenery: immovable upright boxes, found by a grid of 64 ft cells.
        let mut walls = Vec::new();
        let (mut wall_tree, mut wall_cp4_tree) = (Vec::new(), Vec::new());
        let mut wall_cells: HashMap<i64, Vec<usize>> = HashMap::new();
        for w in init.walls.iter().flatten() {
            let mut b = create_box(&w.pos, &w.size, 0.0, &[0.0, 0.0, w.psi]);
            if let Some(m) = w.matrix {
                b.matrix = m;
                b.radius = hypot3(b.half[0], b.half[1], b.half[2]);
            }
            let reach = if w.matrix.is_some() { hypot3(w.size[0], w.size[1], w.size[2]) * 0.5 } else { hypot2(w.size[0], w.size[2]) * 0.5 };
            let index = walls.len();
            for cx in ((w.pos[0] - reach) / WALL_CELL_FT).floor() as i64..=((w.pos[0] + reach) / WALL_CELL_FT).floor() as i64 {
                for cz in ((w.pos[2] - reach) / WALL_CELL_FT).floor() as i64..=((w.pos[2] + reach) / WALL_CELL_FT).floor() as i64 {
                    wall_cells.entry(cell_key(cx, cz)).or_default().push(index);
                }
            }
            walls.push(b);
            wall_tree.push(w.tree.clone().filter(|t| t.truthy()));
            wall_cp4_tree.push(w.cp4_tree);
        }
        // 4x4 Evolution's rocks: their steep faces are walls, each its own triangle, by the same grid.
        let mut faces = Vec::new();
        let mut face_cells: HashMap<i64, Vec<usize>> = HashMap::new();
        if let Some(fd) = &init.faces {
            let mut k = 0;
            while k + 11 < fd.len() {
                let at = |o: usize| [fd[k + o] as f64, fd[k + o + 1] as f64, fd[k + o + 2] as f64];
                if let Some(face) = create_face(&at(0), &at(3), &at(6), Some(&at(9))) {
                    let (c, r) = (face.centre, face.radius);
                    for cx in ((c[0] - r) / WALL_CELL_FT).floor() as i64..=((c[0] + r) / WALL_CELL_FT).floor() as i64 {
                        for cz in ((c[2] - r) / WALL_CELL_FT).floor() as i64..=((c[2] + r) / WALL_CELL_FT).floor() as i64 {
                            face_cells.entry(cell_key(cx, cz)).or_default().push(faces.len());
                        }
                    }
                    faces.push(face);
                }
                k += 12;
            }
        }
        let difficulty = init.difficulty.unwrap_or(difficulty::INTERMEDIATE);
        // MONSTER.INI steeringResponse, taken as r = steeringResponse * 0.1; 0 to 20, as Community Patch 3 lets it go.
        let steering_response = min(20.0, max(0.0, init.steering_response.unwrap_or(10.0))) * 0.1;
        let num = |v: Option<f64>, fallback: f64, lo: f64, hi: f64| match v {
            Some(v) if v.is_finite() => min(hi, max(lo, v)),
            _ => fallback,
        };
        let sonic_track = init.sonic_track;
        let ground_box_step_ft = match init.ground_box_step_ft {
            Some(s) if s > 0.0 => s,
            _ => 2.0,
        };
        let ground_box_base_ft = init.ground_box_base_ft.filter(|v| v.is_finite()).unwrap_or(0.0);
        let sixteen = init.ground_box_depth == Some(16);
        let ra = match (&init.ra0, &init.ra1) {
            (Some(a), Some(b)) => Some((u16_layer(a, sixteen), u16_layer(b, sixteen))),
            _ => None,
        };
        if let Some((a, b)) = &ra {
            terrain_ground.set_ground_boxes(a, b, init.cl0.as_deref(), world_cells, ground_box_base_ft, ground_box_step_ft);
        }

        // The level's boxes. CommPatch4's triangle collision: each model's shape, built once from the track build's
        // triangles, and the static props whose .SRF types the tires grip by.
        let cp4_triangles = (cp4_model || track_triangles || surface_triangles) && rules.collision_mode == Some(1) && init.collision_soups.is_some();
        let mut shapes: HashMap<(String, u64), Option<Arc<CollShape>>> = HashMap::new();
        let mut shape_of = |name: &str, shift_y: f64| -> Option<Arc<CollShape>> {
            let key = (name.to_string(), shift_y.to_bits());
            shapes
                .entry(key)
                .or_insert_with(|| {
                    let soup = init.collision_soups.as_ref()?.get(name)?;
                    let types = soup.surface_types.clone();
                    if shift_y != 0.0 && !shift_y.is_nan() {
                        let mut pos = soup.positions.clone();
                        let mut k = 1;
                        while k < pos.len() {
                            pos[k] -= shift_y as f32;
                            k += 3;
                        }
                        Some(Arc::new(build_coll_shape(&pos, types)))
                    } else {
                        Some(Arc::new(build_coll_shape(&soup.positions, types)))
                    }
                })
                .clone()
        };
        // CP4 beta 0.54 hotfix 2's keyframed shapes (OpenPhotex sim/cp4/kf-shape; docs/CP4_EXE_ANALYSIS.md 20): under
        // the CommPatch4 physics with CP4 collisions an animated model collides by its triangles where its frames put
        // them, one shape a model, posed once a tick on the race clock (`pose_keyframed`). It is no .SRF surface, and
        // needs no solid hull. A model whose shape fails keeps its key here too (the JS map's entry is null).
        let kf_triangles = cp4_model && cp4_triangles && init.keyframed_soups.is_some();
        let mut kf_shapes: HashMap<(String, u64), Option<Arc<CollShape>>> = HashMap::new();
        let mut kf_shape_of = |name: &str, shift_y: f64| -> Option<Arc<CollShape>> {
            let soup = if kf_triangles { init.keyframed_soups.as_ref()?.get(name)? } else { return None };
            kf_shapes
                .entry((name.to_string(), shift_y.to_bits()))
                .or_insert_with(|| {
                    let shift = shift_y != 0.0 && !shift_y.is_nan();
                    let frames: Vec<Vec<f32>> = soup
                        .frames
                        .iter()
                        .map(|f| {
                            let mut pos = f.clone();
                            if shift {
                                let mut k = 1;
                                while k < pos.len() {
                                    pos[k] = (pos[k] as f64 - shift_y) as f32;
                                    k += 3;
                                }
                            }
                            pos
                        })
                        .collect();
                    let shape = build_keyframed_shape(&frames, soup.frame_ticks)?;
                    pose_keyframed_shape(&shape, 0.0);
                    Some(Arc::new(shape))
                })
                .clone()
        };
        // MTM2's and CP4's checkpoint footprints: a type 0 box inside a checkpoint gate's footprint becomes type 11.
        let mtm2_listing = matches!(rules.id, RulesId::Mtm2 | RulesId::Cp4);
        let race_mode = init.race.as_ref().and_then(|r| r.mode.clone());
        let solid_for_all = cp4_model && matches!(race_mode.as_deref(), Some("summit") | Some("drag"));
        let footprint_gates: &[Mtm2Checkpoint] = if mtm2_listing && !solid_for_all && race_mode.as_deref() != Some("summit") {
            match (&init.checkpoint_gates, &init.race) {
                (Some(g), _) => g,
                (None, Some(r)) => &r.checkpoints,
                _ => &[],
            }
        } else {
            &[]
        };
        let network_drivers = if init.net.is_some() { 1.0 } else { 0.0 };
        let mut level_boxes: Vec<SimBox> = Vec::new();
        let mut box_meta: Vec<BoxMeta> = Vec::new();
        let mut moving_objects = Vec::new();
        let mut surface_boxes: Vec<SimBox> = Vec::new();
        // Where each surface box is in `init.boxes` and in `level_boxes`: the page's cameras and racing line meet the
        // same models (CP4 beta 0.54 hotfix 4, docs/CP4_EXE_ANALYSIS.md 21; omc-rules `surface_models`).
        let mut surface_box_at: Vec<(usize, usize)> = Vec::new();
        for (box_source, b0) in init.boxes.iter().enumerate() {
            let box_type = if !footprint_gates.is_empty() && !b0.checkpoint_pole {
                checkpoint_footprint_type(b0.src.box_type, b0.src.position_ft.as_ref(), footprint_gates)
            } else {
                b0.src.box_type
            };
            let src = LevelBoxSource { box_type, ..b0.src.clone() };
            let solid = if b0.src.mass > 0.0 { solid_bounds(b0.bounds.as_ref()) } else { b0.bounds };
            let Some(mut b) = create_level_box(&src, solid.as_ref()) else { continue };
            let mut meta = BoxMeta {
                sit_index: b0.sit_index,
                has_model: b0.model_name.as_deref().is_some_and(|m| !m.is_empty()),
                draw_offset: b0.draw_offset,
                ..BoxMeta::default()
            };
            // CP4's offCentreCollision (10.6): a model whose vertical centre is further from its origin than its height
            // has its box moved onto it.
            let mut shift_y = 0.0;
            if cp4_model && rules.off_centre_collision == Some(true) {
                if let Some(bd) = &b0.bounds {
                    let (cy, h) = ((bd.min[1] + bd.max[1]) / 2.0, bd.max[1] - bd.min[1]);
                    if cy.abs() > h {
                        shift_y = cy;
                        for k in 0..3 {
                            b.pos[k] += b.matrix[k * 3 + 1] * cy;
                        }
                        let o = meta.draw_offset.unwrap_or([0.0; 3]);
                        meta.draw_offset = Some([o[0], o[1] - cy, o[2]]);
                    }
                }
            }
            if let (true, Some(name)) = (cp4_triangles, &b0.model_name) {
                let kf = kf_shape_of(name, shift_y);
                let keyframed = kf.is_some();
                let shape = kf.or_else(|| shape_of(name, shift_y));
                // Surfaces: static props only, not fog, moving or pushable boxes, nor types 6 to 14, nor keyframed (20.2).
                let surface = !keyframed && shape.as_ref().is_some_and(|s| s.surface_types.is_some()) && !(b0.src.mass > 0.0) && !(b0.src.box_type >= 6 && b0.src.box_type <= 14);
                // `surface_triangles`: only the surface models take their triangles.
                if !surface_triangles || surface {
                    b.shape = shape;
                }
                if surface {
                    surface_boxes.push(b.clone());
                    surface_box_at.push((box_source, level_boxes.len()));
                }
            }
            // Moved by a 4x4 Evolution object path: the path's object, or what hangs from it; a `ghost` is moved but
            // met by nothing.
            if let Some(root) = b0.path_root {
                meta.path_root = Some(root);
                meta.attach = b0.attach;
                meta.ghost = b0.ghost;
            }
            if let Some(v) = b0.bvel {
                moving_objects.push((level_boxes.len(), v));
                meta.moving = true;
            }
            level_boxes.push(b);
            box_meta.push(meta);
        }
        let kf_any = !kf_shapes.is_empty();
        let kf_list: Vec<Arc<CollShape>> = kf_shapes.into_values().flatten().collect();
        for (b, m) in level_boxes.iter().zip(box_meta.iter_mut()) {
            m.inert = b.mass == 0.0 && !b.dynamic && !m.moving && m.path_root.is_none();
        }
        // Every surface box counts (CP4's executable takes the first 64, CP4_ENGINE_UPDATES.md 5: a limit of that program,
        // not kept here; converted cities carry hundreds).
        let surface_limit = usize::MAX;
        // The surface boxes CP4 registers are marked (`SimBox::surface_box`): a tire on one gets beta 0.54 hotfix 4's full
        // support (meshFullSupport, 21). The JS's `withSurfaceMeshes` marks the level's own boxes; here the ground keeps
        // copies, so the marks are copied back.
        register_surface_boxes(&mut surface_boxes, surface_limit);
        for (b, &(_, level)) in surface_boxes.iter().zip(&surface_box_at) {
            level_boxes[level].surface_box = b.surface_box;
        }
        // The indices in `init.boxes` of the registered ones, in their order (sim-worker.js `surfaceBoxSources`).
        let surface_box_sources: Vec<usize> = surface_boxes.iter().zip(&surface_box_at).filter(|(b, _)| b.surface_box).map(|(_, &(src, _))| src).collect();
        // CPR's road layer lies over the terrain and is the ground where it does (OpenPhotex world/road.ts). 4x4
        // Evolution's rocks and decks count only when they are under a truck: each truck asks with its own height.
        let layer = |base: TerrainGround, r: &crate::init::RoadInit| {
            let mut g = create_road_ground(base, RoadTriangles { positions: &r.positions, surface_values: &r.surface_values });
            g.rules = Some(rules.clone());
            g
        };
        let mut ground = match (surface_boxes.is_empty(), &init.road, &init.mesh_ground) {
            (true, None, None) => Ground::Terrain(terrain_ground),
            (true, Some(r), None) => Ground::Road(layer(terrain_ground, r)),
            (true, None, Some(m)) => Ground::EvoMesh(layer(terrain_ground, m)),
            (false, None, None) => Ground::Meshes(with_surface_meshes(terrain_ground, &surface_boxes, surface_limit)),
            // No track the port builds has two of them; the JS would layer them.
            _ => return Err(SessionError::NotPorted("a road ground with a mesh ground or CP4's surface meshes over it")),
        };
        drop(surface_boxes);
        // The meshes a computer racer drives on (game/mesh-ground.js): the static models that collide by triangles.
        let tri_meshes = if cp4_triangles {
            create_mesh_ground(
                level_boxes
                    .iter()
                    .enumerate()
                    .filter(|(i, b)| b.shape.is_some() && !(b.mass > 0.0) && !box_meta[*i].moving),
                world_ft,
            )
        } else {
            None
        };
        if let Some(m) = &tri_meshes {
            for &i in &m.level_index {
                box_meta[i].mesh = true;
            }
        }
        // The ground the autopilot and its course read (game/course-ground.js).
        let course_ground = if tri_meshes.is_some() {
            let race = init.race.as_ref();
            let lists = std::iter::once(init.course.as_deref().unwrap_or(&[]))
                .chain(init.route_courses.iter().map(|c| c.as_slice()))
                .chain(race.and_then(|r| r.lane_course.as_deref()))
                .chain(race.and_then(|r| r.cpx_courses.as_ref()).into_iter().flatten().map(|c| c.as_deref().unwrap_or(&[])));
            create_course_ground(lists)
        } else {
            None
        };
        let all_ramps: Vec<SimRamp> = init.ramps.iter().filter_map(|r| create_ramp(&r.src, r.bounds.as_ref())).collect();
        ground.terrain_ground_mut().ramps.clear();

        let mut world = World {
            world_cells,
            world_ft,
            rules,
            physics,
            evo_rules,
            cpr_player_aids: cpr_aids(init.cpr_skill.as_deref()),
            truck_scale: init.truck_scale.unwrap_or(1.0),
            ai_behaviour,
            step,
            max_catch_up,
            difficulty,
            sonic_track,
            ground,
            cp4_model,
            ra,
            ground_box_step_ft,
            ground_box_base_ft,
            walls,
            wall_tree,
            wall_cp4_tree,
            wall_cells,
            faces,
            face_cells,
            tri_meshes,
            course_ground,
            course: Vec::new(),
            routes: Vec::new(),
            course_lifted: false,
            mirrored: Vec::new(),
            cpx_courses: Vec::new(),
            frame_dt: None,
            all_ramps,
            mtm2_listing,
            solid_for_all,
            network_drivers,
            list_cells: ListCells { n: max(1.0, js_round(world_ft / LIST_CELL_FT)) as i64 },
            chain_fast: false,
            online: init.net.is_some(),
            v6_world: init.v6_world,
            init_shift_in_auto: init.shift_in_auto,
            steering_response,
            steer_curve_mode: if init.steer_curve_mode == Some(1) { 1 } else { 0 },
            steer_range: num(init.steer_range, 90.0, 5.0, 100.0),
            steer_expo: num(init.steer_expo, 100.0, 0.0, 100.0),
            steer_speed_sens: num(init.steer_speed_sens, 35.0, 0.0, 100.0),
            checkpoint_heli: init.checkpoint_heli,
            heli_response: init.heli_response,
            cp4_rules_055: init.cp4_rules_055,
            has_extension: extension_payload.is_some(),
            rink_ground: crate::extensions::extension_rink_ground(extension_payload.as_ref()),
        };

        // The course's straights with the arcs built between them, over the ground the probes see (MTM2_PHYSICS.md
        // 12, 14.22). A course the game cannot build is no course. Under the OMTM2 drivers the joins the game's arc
        // rule cannot drive are rebuilt (game/course-repair.js).
        let options = CourseBuildOptions { sonic_track, grip_k: Some(if sonic_track && difficulty == difficulty::PROFESSIONAL { 2.0 } else { 1.75 }) };
        let lifted_flag = std::cell::Cell::new(false);
        let straights_changed = |raw: &[SitStraightInput], lifted: &[SitStraightInput]| {
            raw.iter().zip(lifted).any(|(a, b)| a.start_ft[0] != b.start_ft[0] || a.start_ft[2] != b.start_ft[2] || a.end_ft[0] != b.end_ft[0] || a.end_ft[2] != b.end_ft[2])
        };
        let race_built = |world: &World, straights: &[SitStraightInput]| -> Vec<CourseSegment> {
            let wf = world.world_ft;
            let lifted = lift_straights(straights, wf);
            let [csx, csz] = closing_shift(&lifted, wf);
            let changed = straights_changed(straights, &lifted) || (csx != 0.0 || csz != 0.0);
            if changed { lifted_flag.set(true); }
            let h = |x: f64, z: f64| if changed { world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf)) } else { world.ap_height(x, z) };
            let built = bridge_broken_joins(build_lifted_course(&lifted, &h, &options, wf), &h, &options).0;
            if world.ai_behaviour == AiBehaviour::Omtm2 { repair_course(built, &h, &options).0 } else { built }
        };
        let built = |world: &World, straights: &[SitStraightInput]| -> Vec<CourseSegment> {
            let wf = world.world_ft;
            let lifted = lift_straights(straights, wf);
            let [csx, csz] = closing_shift(&lifted, wf);
            let changed = straights_changed(straights, &lifted) || (csx != 0.0 || csz != 0.0);
            let h = |x: f64, z: f64| if changed { world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf)) } else { world.ap_height(x, z) };
            build_lifted_course(&lifted, &h, &options, wf)
        };
        world.course = usable_course(race_built(&world, init.course.as_deref().unwrap_or(&[])));
        // The SIT's other courses (game/course-route.js).
        world.routes = init.route_courses.iter().map(|c| usable_course(race_built(&world, c))).filter(|c| !c.is_empty()).collect();
        world.course_lifted = lifted_flag.get();
        // The computer trucks steer by the game's frame time: `opponentFps` is the frame rate they drive as if the
        // game ran at; CP4 runs the autopilot once a tick with the whole tick as its frame time (10.2).
        if let Some(fps) = init.opponent_fps {
            if (10.0..=240.0).contains(&fps) {
                world.frame_dt = Some(1.0 / fps);
            }
        }
        if cp4_model {
            world.frame_dt = world.rules.tick_s;
        }
        // AI Speed (Community Patch 3): the computer trucks' target speed and torque, never the player's.
        let cpu_ai_speed = ai_speed::ai_speed_factor(init.ai_speed);
        let course_len = world.course.len();
        let summit_race = race_mode.as_deref() == Some("summit");
        let mut trucks = Vec::with_capacity(init.trucks.len());
        for (i, spec) in init.trucks.iter().enumerate() {
            trucks.push(create_truck(&world, &init, spec, i, course_len, summit_race, cpu_ai_speed)?);
        }
        if trucks.is_empty() {
            return Err(SessionError::Invalid("no trucks".into()));
        }
        // Under CPR physics a CPR car drives by CART.EXE's autopilot on the SIT course (game/cpr-driver.js,
        // CPR_PHYSICS.md 14.2), every one of them: the player's gives the aids and drives under Full Autopilot.
        if physics == PhysicsModel::Cpr && !world.course.is_empty() {
            let segs = Arc::new(cpr_course(&world.course));
            let line: Vec<CprLinePoint> = init
                .cpr_line
                .iter()
                .flatten()
                .filter_map(|p| Some(CprLinePoint { pos: p.pos?, left: p.left.unwrap_or(f64::NAN), right: p.right.unwrap_or(f64::NAN) }))
                .collect();
            let width = Arc::new(create_width_lookup(&line));
            for t in trucks.iter_mut() {
                let (true, false, Some(part)) = (t.cpr_car, t.remote, t.model.cpr()) else { continue };
                let p = &part.params;
                let aero = cpr::cpr_aero(&p.cpr.spec.setup);
                t.cpr_figures = Some(cpr_car_figures(
                    p.weight_lb,
                    p.front_axle_z,
                    p.rear_axle_z,
                    &p.cpr.spec.wheel_anchors,
                    p.cpr.spec.setup.steering_lock,
                    aero.cl,
                    aero.cd,
                    cpr::CPR_CAR.ref_area_ft2,
                    cpr::CPR_AIR_DENSITY,
                ));
                t.cpr_driver = Some(create_cpr_driver(segs.clone(), width.clone()));
            }
        }

        let race_init = init.race.as_ref();
        let cpx_rules = race_init.and_then(|r| r.race_rules.clone());
        let cpx_m = cpx_rules.as_ref().map_or(0, |c| c.mode);
        let drag_mode = race_mode.as_deref() == Some("drag")
            && race_init.map_or(0, |r| r.checkpoints.len()) >= if cpx_m == cpx_mode::DRAG { 1 } else { 4 };
        let parallel = cpx_m == cpx_mode::PARALLEL;
        let lane_of = |i: usize| init.trucks[i].lane.unwrap_or(i);
        // CP4 beta 0.55: a truck at rest is righted in place on every difficulty, and an autopilot truck held within
        // 30 ft for 5 s is lifted (OpenPhotex recovery `cpu_self_right`, `cpuSelfRight`); any race but a drag.
        if world.cp4_rules_055.cpu_self_right && !drag_mode {
            for t in trucks.iter_mut() {
                t.recovery.cpu_self_right = true;
            }
        }
        let mut drag = if drag_mode {
            let r = race_init.expect("a drag race");
            let used = [0, 1].map(|lane| (0..init.trucks.len()).any(|i| lane_of(i) == lane));
            let rules = if world.rules.id == RulesId::Mtm1 { DragRules::Mtm1 } else { DragRules::Cp3 };
            let cpx = if cpx_m == cpx_mode::DRAG { cpx_rules.as_ref() } else { None };
            Some(create_drag(&r.checkpoints, used, rules, cpx, r.laps.unwrap_or(1.0)))
        } else {
            None
        };
        let mut race = race_init.map(|r| {
            let cps = if drag_mode {
                Vec::new()
            } else if let (Some(c), true) = (&cpx_rules, parallel || cpx_m == cpx_mode::RACE) {
                race_slot_checkpoints(&r.checkpoints, &c.boxes)
            } else {
                race_checkpoints(&r.checkpoints)
            };
            let players: Vec<bool> = trucks.iter().enumerate().map(|(i, t)| (i == 0 && !t.autopilot) || t.remote).collect();
            let laps = if drag_mode { 1 } else { r.laps.map_or(3, |l| to_int32(l).max(0) as u32) };
            let kind = if !drag_mode && summit_race { RaceKind::Summit } else { RaceKind::Circuit };
            create_race(
                &players,
                cps,
                if drag_mode { &[] } else { &world.course },
                laps,
                difficulty,
                kind,
                cp4_model,
                if cp4_model { substeps_n as f64 } else { 1.0 },
            )
        });
        // CP4 2.0.52.4's tide (CP4_ENGINE_UPDATES.md 7.4): the track's water steps once a physics tick from the green.
        let tide = match (cp4_model, init.water_level_ft) {
            (true, Some(w)) => Some(create_tide(Some(js_round(w * 2.0)), world.rules.tick_s.unwrap_or(0.04), weather == weather::SNOW)),
            _ => None,
        };
        let tide_substeps = if cp4_model { substeps_n } else { 1 };
        let modern_ramps = vec![ModernRampState::default(); if world.all_ramps.iter().any(|r| r.modern.is_some()) { trucks.len() } else { 0 }];
        let net_policy_cp4 = init.net.as_ref().and_then(|n| n.policy.as_deref()) == Some("cp4");
        if let Some(race) = race.as_mut() {
            // 4x4 Evolution 2's physics: a checkpoint counts driven through either way (EVO2_PHYSICS.md 12).
            race.two_way = world.evo_rules.as_ref().is_some_and(|r| r.two_way_checkpoints);
            // A .CPX race's lanes: lane 1 the first start slot.
            if cpx_rules.is_some() {
                for (i, rt) in race.trucks.iter_mut().enumerate() {
                    let l = init.trucks.get(i).map_or(i, |_| lane_of(i));
                    rt.lane = if l == 0 { 1 } else if l == 1 { 2 } else { 0 };
                }
            }
            // A CP4 room: only a truck's own machine counts its passes.
            if net_policy_cp4 {
                for (i, rt) in race.trucks.iter_mut().enumerate() {
                    if trucks[i].remote {
                        rt.passes_from_owner = true;
                    }
                }
            }
            if parallel {
                race.all_finish = true;
            }
        }
        let cpx_walls = cpx_rules.as_ref().filter(|c| !c.walls.is_empty()).map(|c| wall_grid(wall_pieces(&c.walls), 64.0, world_ft));
        let penalties = if parallel {
            let c = cpx_rules.as_ref().expect("rules");
            Some(create_penalties(
                trucks.len(),
                if c.penalty_ms != 0.0 { c.penalty_ms } else { 5000.0 },
                if c.rearm_ms != 0.0 { c.rearm_ms } else { 1000.0 },
            ))
        } else {
            None
        };
        let cpx_timeout = if parallel { Some(cpx_timeout_s(cpx_rules.as_ref().expect("rules"), race_init.and_then(|r| r.laps).unwrap_or(1.0))) } else { None };

        if let Some(d) = drag.as_mut() {
            let r = race_init.expect("a drag race");
            if let Some(race) = race.as_mut() {
                race.start_time = f64::INFINITY;
            }
            let beam = &r.checkpoints[0].gate;
            // Lane 1 drives the SIT's course 2; a strip without one gets lane 0's, mirrored.
            let other = match &r.lane_course {
                Some(c) if !c.is_empty() => c.clone(),
                _ => mirror_course(init.course.as_deref().unwrap_or(&[]), &beam.position, beam.angles[2]),
            };
            world.mirrored = built(&world, &other);
            for (i, t) in trucks.iter_mut().enumerate() {
                t.lane = lane_of(i);
                t.ap = Some(TruckAp { course: if t.lane == 1 { CourseRef::Mirrored } else { CourseRef::Main }, drag_mode: true });
                t.drag_mode = true;
                // CP4 beta 0.55's "stay crashed": a drag truck is never the player's for the reset (`dragNoRecovery`).
                if world.cp4_rules_055.drag_stay_crashed {
                    t.recovery.player = false;
                }
                t.front_z = t.params.hubs.iter().map(|q| q[2]).fold(f64::NEG_INFINITY, max) + t.params.tire_radius_ft;
                t.stage_depth = init.trucks[i].stage_depth;
                t.launch = init.trucks[i].launch.filter(|v| v.is_finite());
            }
            trucks[0].auto_stage = r.auto_stage;
            if net_policy_cp4 {
                for t in &trucks {
                    if t.remote {
                        if let Some(l) = d.lanes.get_mut(t.lane) {
                            l.remote = true;
                        }
                    }
                }
            }
        }
        // A .CPX drag or Parallel race's courses: lane 1 drives course 0, lane 2 course 1, and a lead-in is driven
        // once before its then-course.
        if let (Some(c), true) = (&cpx_rules, drag.is_some() || parallel) {
            world.cpx_courses = race_init
                .and_then(|r| r.cpx_courses.as_ref())
                .map(|all| all.iter().map(|c| c.as_ref().filter(|c| !c.is_empty()).map(|c| built(&world, c))).collect())
                .unwrap_or_default();
            for (i, t) in trucks.iter_mut().enumerate() {
                if parallel {
                    t.lane = lane_of(i);
                    let k = if t.lane == 1 { 1 } else { 0 };
                    let course = if world.cpx_courses.get(k).is_some_and(|c| c.is_some()) { CourseRef::Cpx(k) } else { CourseRef::Main };
                    t.ap = Some(TruckAp { course, drag_mode: false });
                }
                let lane_course: i64 = if t.lane == 0 { 0 } else if t.lane == 1 { 1 } else { -1 };
                let lead = c.courses.iter().find(|x| x.then_course == lane_course);
                let lead_course = lead.filter(|l| world.cpx_courses.get(l.course).is_some_and(|c| c.is_some()));
                match (lead_course, t.ap) {
                    (Some(l), Some(ap)) => {
                        let length = world.cpx_courses[l.course].as_ref().map_or(0, |c| c.len());
                        t.lead_in = Some(LeadIn { length, then: ap.course, then_index: lane_course });
                        t.ap = Some(TruckAp { course: CourseRef::Cpx(l.course), ..ap });
                        t.state.ap.segment = 0;
                        t.course_index = l.course as i64;
                    }
                    _ => t.course_index = max(0.0, lane_course as f64) as i64,
                }
            }
        }

        let crossings = create_crossing_log(trucks.len());
        let laps_led = vec![0; trucks.len()];
        let mut rumble_field = None;
        if let Some(summit) = race.as_ref().and_then(|r| r.summit.as_ref()) {
            // The ground, and the top of any ground box on it: as a second layer when it stands clear of the ground.
            let layers = |x: f64, z: f64| -> Layers {
                let g = world.ground.height(x, z);
                let Some((ra0, ra1)) = &world.ra else { return Layers { lo: g, hi: None, box_top: None } };
                let m = (world_cells - 1) as i32;
                let i = ((to_int32(z * 256.0) >> 13) & m) as usize * world_cells + ((to_int32(x * 256.0) >> 13) & m) as usize;
                if ra0[i] == ra1[i] {
                    return Layers { lo: g, hi: None, box_top: None };
                }
                let lo = ground_box_base_ft + ra0[i] as f64 * ground_box_step_ft;
                let hi = ground_box_base_ft + ra1[i] as f64 * ground_box_step_ft;
                if lo > g + 12.0 {
                    Layers { lo: g, hi: Some(hi), box_top: Some([false, true]) }
                } else {
                    Layers { lo: max(g, hi), hi: None, box_top: Some([hi > g + 0.5, false]) }
                }
            };
            rumble_field = Some(build_rumble_field(&summit.zone, layers));
            let aggression = match difficulty {
                0 => 0.35,
                2 => 0.85,
                _ => 0.6,
            };
            for (i, t) in trucks.iter_mut().enumerate() {
                t.recovery.summit = true;
                // Every truck gets a driver, so the player's full autopilot drives a Rumble too.
                t.rumble = Some(create_rumble_driver(min(1.0, aggression + ((i as f64 * 0.37) % 0.3) - 0.15)));
                // A computer truck recovers as the player does (an addition).
                if t.autopilot && !t.remote {
                    t.recovery.player = true;
                    t.recovery.autopilot = false;
                }
            }
        }
        // A truck an extension keeps out of the race (Race & Rumble's blockers) has no checkpoint left to take: it never
        // passes or misses one, and never closes a lap.
        let mut out_of_race = vec![false; trucks.len()];
        if let (Some(r), Some(e), None) = (race.as_mut(), extension.as_ref(), drag.as_ref()) {
            if r.summit.is_none() && e.out_of_race(0).is_some() {
                let n_cp = r.checkpoints.len();
                for (i, rt) in r.trucks.iter_mut().enumerate() {
                    if e.out_of_race(i) == Some(true) {
                        out_of_race[i] = true;
                        rt.checkpoint = n_cp;
                    }
                }
            }
        }
        // The EVO computer drivers follow the track's AI line (game/evo-driver.js), at the race's skill.
        let evo_line = match (&init.evo_line, ai_behaviour) {
            (Some(l), AiBehaviour::Evo) if l.points.len() > 10 => Some(Arc::new(evo_ai_line(&l.points, &l.speeds))),
            _ => None,
        };
        if let (Some(race), Some(line)) = (&race, &evo_line) {
            if race.summit.is_none() && drag.is_none() && !world.course.is_empty() {
                let level = min(4.0, max(1.0, difficulty as f64 + 1.0));
                for (i, t) in trucks.iter_mut().enumerate() {
                    if !t.autopilot || t.remote || t.cpr_driver.is_some() || out_of_race[i] {
                        continue;
                    }
                    t.evo_driver = Some(create_evo_driver(line.clone(), level));
                }
            }
        }
        // Computer racers' own recovery (game/racer-recovery.js), control (game/cpu-control.js) and pace
        // (game/cpu-pace.js): the OMTM2 drivers only. ai-lab may turn the extra layers off.
        let tuning = init.ai_tuning.as_ref();
        let extra_drivers = tuning.and_then(|t| t.extra_drivers).unwrap_or(true);
        let use_control = extra_drivers && tuning.and_then(|t| t.use_control).unwrap_or(true);
        let any_neural = init.ai_neural.is_some() || init.ai_neural_trucks.as_ref().is_some_and(|v| v.iter().any(|p| p.is_some()));
        let use_recovery = if any_neural { true } else { extra_drivers && tuning.and_then(|t| t.use_recovery).unwrap_or(true) };
        let use_pace = extra_drivers && tuning.and_then(|t| t.use_pace).unwrap_or(true);
        if let Some(race) = &race {
            if race.summit.is_none() && drag.is_none() && !world.course.is_empty() && ai_behaviour == AiBehaviour::Omtm2 {
                for (i, t) in trucks.iter_mut().enumerate() {
                    if !t.autopilot || t.remote || t.cpr_driver.is_some() || out_of_race[i] {
                        continue;
                    }
                    if use_recovery {
                        t.racer_recovery = Some(create_racer_recovery(true, true));
                    }
                    if use_control {
                        t.cpu_control = Some(create_cpu_control_tuned(tuning));
                    }
                    if use_pace {
                        t.cpu_pace = Some(create_cpu_pace_tuned(world.course.len(), tuning));
                        t.pace = Some(1.0);
                    }
                }
            }
        }
        // The list without going through it: only where it pays, a level of CHAIN_FAST_INERT inert boxes or more.
        world.chain_fast = !world.has_extension
            && world_ft % LIST_CELL_FT == 0.0
            && box_meta.iter().filter(|m| m.inert && !m.ghost).count() >= CHAIN_FAST_INERT;
        // 4x4 Evolution 2's object paths (docs/EVO2_EXE_ANALYSIS.md 6.7): each moves its object's box, and the boxes
        // that hang from it at their places against it, every step.
        let path_runs: Vec<PathRun> = init
            .paths
            .iter()
            .filter_map(|p| {
                let runner = create_evo_path_runner(&p.path, p.bottom.unwrap_or(0.0))?;
                let members: Vec<usize> = (0..level_boxes.len()).filter(|&k| box_meta[k].path_root == Some(p.sit_index)).collect();
                let root = *members.iter().find(|&&k| box_meta[k].sit_index == Some(p.sit_index))?;
                Some(PathRun { runner, number: p.number, root, members })
            })
            .collect();
        // The track's script (OpenPhotex parseEvoScript), as 4x42.exe runs it every frame (0x455140).
        let script = init.script.as_ref().map(|sc| Script {
            rules: sc.rules.clone(),
            triggers: sc
                .triggers
                .iter()
                .map(|t| {
                    let mut matrix = [0.0; 9];
                    euler_to_matrix(t.orient[0], t.orient[1], t.orient[2], &mut matrix);
                    (t.name.clone(), ScriptTriggerBox { pos: t.pos, size: t.size, matrix })
                })
                .collect(),
            flags: HashMap::new(),
            last_message: None,
        });
        let crush_cars = init.top_crush.iter().map(|c| create_top_crush(&c.src, c.body_bounds.as_ref(), c.cab_bounds.as_ref(), world_ft)).collect();
        for t in trucks.iter_mut() {
            t.previous = truck_snapshot(t);
        }
        trucks[0].ap_level = if trucks[0].autopilot { 2 } else { 0 };
        let remote_policy = match init.net.as_ref().and_then(|n| n.policy.as_deref()) {
            Some("smooth") => RemotePolicy::Smooth,
            Some("cp4") => RemotePolicy::Cp4,
            _ => RemotePolicy::Legacy,
        };
        let cp4_net = remote_policy == RemotePolicy::Cp4;
        let n = trucks.len();
        let trucks_n = trucks.len();
        let list_count = world.list_cells.count();
        let boxes_n = level_boxes.len();
        let box_before = level_boxes.iter().map(|b| (b.pos, b.matrix)).collect();
        let parts = crate::truck_parts::TruckParts::new(part_specs, crash_damage && world.rules.crash_damage);
        let mut session = Session {
            world,
            trucks,
            race,
            drag,
            ai_neural,
            ai_neural_mask,
            ai_neural_trucks,
            contact_record: false,
            contact_active: HashMap::new(),
            contact_events: Vec::new(),
            ai_neural_teacher,
            teacher_controls: vec![None; trucks_n],
            neural_last_features: vec![None; trucks_n],
            neural_record_features: false,
            neural_static: std::cell::RefCell::new(Vec::new()),
            level_boxes,
            box_meta,
            evo_world: init.evo_world,
            moving_objects,
            crush_cars,
            crush_edges: create_edge_state(),
            rumble_field,
            gold: Gold::default(),
            reversed: false,
            time: 0.0,
            started: false,
            keys: Keys::default(),
            keep_previous: true,
            pending_action: None,
            carried: (false, false, false, false),
            cpx_rules,
            cpx_mode: cpx_m,
            parallel,
            cpx_walls,
            penalties,
            cpx_timeout,
            path_runs,
            script,
            script_messages: Vec::new(),
            fallen: Vec::new(),
            first_finish_at: None,
            penalty_events: Vec::new(),
            tide,
            tide_substeps,
            tide_calls: 0,
            modern_ramps,
            modern_calls: 0,
            kf_any,
            kf_shapes: kf_list,
            surface_box_sources,
            kf_clock: 0.0,
            kf_calls: 0,
            kf_tick_end: 0.0,
            crossings,
            laps_led,
            miss_holds: Vec::new(),
            listed: Vec::new(),
            list_grid: vec![Vec::new(); list_count],
            chain: Chain::default(),
            stirring: Vec::new(),
            before: Vec::new(),
            dirty: Vec::new(),
            dirty_flag: vec![false; boxes_n],
            box_before,
            pair_met: HashMap::new(),
            pair_step: 0,
            obstacle_grid: None,
            box_safe: vec![BoxSafe::default(); boxes_n],
            box_pairs: BoxPairScratch::default(),
            heli_calls: 0,
            remote_policy,
            cp4_sync: if cp4_net { Some(create_cp4_sync(world_ft, 0.0, 0.0)) } else { None },
            wall_now: 0.0,
            wall_dt: 0.0,
            hit_net: if cp4_net {
                (0..n)
                    .map(|_| HitNet {
                        contact_at: f64::NEG_INFINITY,
                        sent_at: f64::NEG_INFINITY,
                        lin: [0.0; 3],
                        ang: [0.0; 3],
                        source: None,
                        pending: None,
                        budget: cp4_sync::Budget::default(),
                        history: Vec::new(),
                    })
                    .collect()
            } else {
                Vec::new()
            },
            sent_progress: vec![None; n],
            last_net_tick: None,
            scratch_walls: Vec::new(),
            scratch_seen: Vec::new(),
            scratch_near: Vec::new(),
            scratch_positions: Vec::new(),
            scratch_grounds: Vec::new(),
            extension: None,
            net_authority: init.net.as_ref().and_then(|n| n.authority.clone()),
            out_of_race,
            ext_touches: Vec::new(),
            ext_held: vec![false; n],
            mutator: None,
            loose: Vec::new(),
            loose_order: std::collections::VecDeque::new(),
            parts,
        };
        if let Some(e) = extension.as_mut() {
            e.start(&mut session);
        }
        session.extension = extension;
        if let Some(mut m) = mutator {
            m.start(&mut session);
            session.mutator = Some(m);
        }
        if session.world.chain_fast {
            session.obstacle_grid = Some(build_obstacle_grid(&session.world, &session.level_boxes, &session.box_meta));
        }
        // Each object starts where its path starts, not where the SIT shows it.
        for r in 0..session.path_runs.len() {
            session.place_path(r, true);
        }
        Ok(session)
    }

    /// The simulated time, seconds (`now`).
    pub fn now(&self) -> f64 {
        self.time
    }

    /// The boxes the session registered as CP4 surface boxes (.SRF models), as indices in the init's `boxes`, in their
    /// order (sim-worker.js `surfaceBoxSources` and the worker's `surfaceBoxes` call; omc-assets `surface_models`).
    pub fn surface_box_sources(&self) -> &[usize] {
        &self.surface_box_sources
    }

    /// An online room's extension race: "owner" decides the mode's state, "follower" takes it (`netRole.authority`).
    pub fn net_authority(&self) -> Option<&str> {
        self.net_authority.as_deref()
    }

    /// The extension mode's runtime, if the race plays one (`extensionSession`).
    pub fn extension(&self) -> Option<&dyn crate::extensions::ExtensionRuntime> {
        self.extension.as_deref()
    }

    /// Whether truck `i` is kept out of the race (`rt.outOfRace`).
    pub fn out_of_race(&self, i: usize) -> bool {
        self.out_of_race.get(i).copied().unwrap_or(false)
    }

    /// The no-headway helicopter for truck `i` with its patience (`watchHeadway(t, patience)`), for the runtimes.
    pub(crate) fn watch_headway_of(&mut self, i: usize, patience: f64) {
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        watch_headway(&env, &mut self.trucks[i], patience);
    }

    /// Truck `i` set down at `pos` facing `heading`, in Park and at rest, with no helicopter, flight, exit or headway
    /// (party-common.js `placeTruck`'s `createTruckState` and the fields it clears).
    pub(crate) fn set_truck_down(&mut self, i: usize, pos: [f64; 3], heading: f64) {
        let t = &mut self.trucks[i];
        t.state = create_truck_state(&pos, heading, gear::PARK, Some(&t.params));
        t.heli_visual = None;
        t.flight = None;
        t.exit = None;
        t.headway = None;
    }

    /// Truck `i`'s headway watch dropped (`truck.headway = null`).
    pub(crate) fn clear_headway(&mut self, i: usize) {
        self.trucks[i].headway = None;
    }

    /// The level's walls (`init.walls`).
    pub(crate) fn wall_boxes(&self) -> &[SimBox] {
        &self.world.walls
    }

    /// Every ramp of the level (`allRamps`).
    pub(crate) fn all_ramps(&self) -> &[SimRamp] {
        &self.world.all_ramps
    }

    /// The level box with SIT index `sit`.
    pub(crate) fn level_box_of_sit(&self, sit: i64) -> Option<usize> {
        self.box_meta.iter().position(|m| m.sit_index == Some(sit))
    }

    /// The poses the boxes moved so far have now are what the next step starts from (`keepBoxes`).
    fn keep_boxes(&mut self) {
        for &k in &self.dirty {
            self.box_before[k] = (self.level_boxes[k].pos, self.level_boxes[k].matrix);
        }
    }

    /// Level box `k`'s pose goes out with the reply (`dirty.add(box)`).
    pub(crate) fn mark_box_dirty(&mut self, k: usize) {
        if !self.dirty_flag[k] {
            self.dirty_flag[k] = true;
            self.dirty.push(k);
        }
    }

    /// Runs `f` on the extension's runtime with the whole session (the runtime taken out meanwhile).
    fn with_extension<R>(&mut self, f: impl FnOnce(&mut dyn crate::extensions::ExtensionRuntime, &mut Session) -> R) -> Option<R> {
        let mut e = self.extension.take()?;
        let r = f(e.as_mut(), self);
        self.extension = Some(e);
        Some(r)
    }

    /// Runs `f` on Loose Wheels' runtime with the whole session (`mutator`).
    fn with_mutator<R>(&mut self, f: impl FnOnce(&mut dyn crate::extensions::ExtensionRuntime, &mut Session) -> R) -> Option<R> {
        let mut m = self.mutator.take()?;
        let r = f(m.as_mut(), self);
        self.mutator = Some(m);
        Some(r)
    }

    /// The mode's runtime itself, for the tests (`extensionSession.debug`).
    pub fn extension_debug(&mut self) -> Option<&mut dyn std::any::Any> {
        self.extension.as_mut().and_then(|e| e.debug())
    }

    /// Loose Wheels' runtime itself, for the tests (`mutator.debug`).
    pub fn mutator_debug(&mut self) -> Option<&mut dyn std::any::Any> {
        self.mutator.as_mut().and_then(|m| m.debug())
    }

    /// Loose Wheels' runtime, if the race has Wheels damage (`mutator`).
    pub fn mutator(&self) -> Option<&dyn crate::extensions::ExtensionRuntime> {
        self.mutator.as_deref()
    }

    /// A runtime's thrown box (`movableBoxes`): `owner` 0 the mode, 1 the mutator, 2 the trucks' parts; kept in that
    /// order. Past the most there are at once (`MOST_LOOSE`, all owners together) the oldest goes: the owner finds its
    /// box gone (`loose_box`).
    pub(crate) fn add_loose_box(&mut self, owner: u8, id: u64, sim: SimBox) {
        let at = self.loose.iter().position(|b| b.owner > owner).unwrap_or(self.loose.len());
        let safe = BoxSafe::default();
        self.loose.insert(at, LooseBox { owner, id, sim, safe });
        self.loose_order.push_back((owner, id));
        while self.loose_order.len() > crate::extensions::loose_wheels_core::MOST_LOOSE {
            let Some((owner, id)) = self.loose_order.pop_front() else { break };
            self.loose.retain(|b| b.owner != owner || b.id != id);
        }
    }

    /// A runtime's thrown box, by its number.
    pub(crate) fn loose_box(&self, owner: u8, id: u64) -> Option<&SimBox> {
        self.loose.iter().find(|b| b.owner == owner && b.id == id).map(|b| &b.sim)
    }

    /// The boxes the runtimes threw (the JS's `movableBoxes`, every truck meets them), the mode's first.
    pub fn loose_boxes(&self) -> impl Iterator<Item = &SimBox> {
        self.loose.iter().map(|b| &b.sim)
    }

    /// Whether truck `i` is a 4x4 Evolution vehicle on its own figures (`t.evoVehicle`, `!!spec.truck.evo`): race.js
    /// `playerEvo`, which shows the transfer case's indicator.
    pub fn evo_vehicle(&self, i: usize) -> bool {
        self.trucks.get(i).is_some_and(|t| t.evo_vehicle)
    }

    /// Whether truck `i` is a CART Precision Racing car (`t.cprCar`).
    pub fn cpr_vehicle(&self, i: usize) -> bool {
        self.trucks.get(i).is_some_and(|t| t.cpr_car)
    }

    /// Whether truck `i` is carried by the player's helicopter (`t.flight`).
    pub fn in_flight(&self, i: usize) -> bool {
        self.trucks.get(i).is_some_and(|t| t.flight.is_some())
    }

    /// Truck `i` out of the race (Combat's `takeOut`): no checkpoint left to take, finished, and no recovery.
    pub(crate) fn take_out_of_race(&mut self, i: usize) {
        if let Some(r) = self.race.as_mut() {
            let n = r.checkpoints.len();
            if let Some(rt) = r.trucks.get_mut(i) {
                rt.checkpoint = n;
                rt.finished = true;
            }
        }
        if let Some(o) = self.out_of_race.get_mut(i) {
            *o = true;
        }
        let t = &mut self.trucks[i];
        t.recovery.autopilot = false;
        t.recovery.player = false;
    }

    /// The helicopter for truck `i`, set down on course segment `segment` as for a missed checkpoint (`env.liftTo`).
    pub(crate) fn lift_to(&mut self, i: usize, segment: usize) -> bool {
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        lift_to_segment(&env, &mut self.trucks[i], segment)
    }

    /// What the course's own driving added to truck `i`'s wheel, dropped (Combat's ram: `cpuControl.bias`,
    /// `racerRecovery.bias`).
    pub(crate) fn clear_course_bias(&mut self, i: usize) {
        let t = &mut self.trucks[i];
        if let Some(c) = t.cpu_control.as_mut() {
            c.bias = 0.0;
        }
        if let Some(r) = t.racer_recovery.as_mut() {
            r.bias = 0.0;
        }
    }

    /// The no-headway helicopter for truck `i` with the session's own patience (`watchHeadway(t)`).
    pub(crate) fn watch_headway_default(&mut self, i: usize) {
        self.watch_headway_of(i, NO_HEADWAY_S);
    }

    /// The player's truck's pose (`snapshot`).
    pub fn snapshot(&self) -> Snapshot {
        truck_snapshot(&self.trucks[0])
    }
}

/// One truck of the grid (`specs.map` in `createSession`).
fn create_truck(
    world: &World, init: &SessionInit, spec: &TruckInit, i: usize, course_len: usize, summit_race: bool, cpu_ai_speed: Option<f64>,
) -> Result<Truck, SessionError> {
    let difficulty = world.difficulty;
    let race_mode = init.race.as_ref().and_then(|r| r.mode.as_deref());
    // The game copies the player's gearbox setting to every truck, which the MTM1 and MTM2 computer drivers keep; the
    // OMTM2 and EVO drivers always use the automatic box. CP4 2.0.52.4: computer trucks in drags shift themselves.
    let cpu_auto = spec.autopilot
        && (matches!(world.ai_behaviour, AiBehaviour::Omtm2 | AiBehaviour::Evo) || (world.cp4_model && race_mode == Some("drag")));
    let own = spec.setup.clone().unwrap_or_default();
    let setup = Mtm2TruckSetup {
        difficulty: Some(own.mtm2.difficulty.unwrap_or(difficulty)),
        auto_shift: Some(if cpu_auto { true } else { own.mtm2.auto_shift.or(init.auto_shift).unwrap_or(true) }),
        ..own.mtm2.clone()
    };
    let heading = spec.start.heading.unwrap_or(0.0);
    let tire = spec.truck.spec.tire.unwrap_or_default();
    let (params, mut state, model) = if world.physics == PhysicsModel::Cpr && spec.truck.cpr {
        // A CPR car on its own figures and the player's Garage setup (`setup.cpr`; the stock one for the others). The
        // first truck carries the Skill Level's aids (CPR_PHYSICS.md 14.3), even on autopilot (the JS's `i === 0`); a
        // computer car brakes with ABS.
        let anchors = spec.truck.spec.anchors.as_deref().unwrap_or(&[]);
        let anchors: [[f64; 3]; 4] =
            anchors.try_into().map_err(|_| SessionError::Invalid(format!("truck {i}: a CPR car without its four wheel anchors")))?;
        let aids = if i == 0 && !spec.remote {
            let a = &world.cpr_player_aids;
            Some(cpr::CprAidsInput { abs: Some(a.abs), traction_control: Some(a.traction_control), grip_scale: Some(a.grip_scale), offroad_grip: a.offroad_grip })
        } else {
            None
        };
        let figures = cpr::cpr_spec(&anchors, spec.truck.spec.scrape_points.as_deref().unwrap_or(&[]), own.cpr.clone().map(|c| c.into_setup()));
        let mut p = cpr::create_cpr_params(
            &figures,
            &tire,
            &cpr::CprCarSetup { cpu: Some(spec.autopilot), auto_shift: setup.auto_shift, difficulty: Some(difficulty), aids },
        );
        crate::truck_scale::scale_cpr(&mut p, world.truck_scale);
        let st = cpr::create_cpr_truck_state(&spec.start.pos, heading, gear::FIRST, &p);
        let part = CprPart { safe: st.cpr.clone(), state: st.cpr, params: p };
        (part.params.base.clone(), st.base, TruckModel::Cpr(Box::new(part)))
    } else if let (PhysicsModel::Evo, Some(rules)) = (world.physics, world.evo_rules.as_ref()) {
        // An Evo vehicle drives on its own .TRK figures (`truck.evo`); any other on MTM2's figures for it, its MTM2 grip
        // factor included (OpenPhotex evoSpecFromMtm2: the JS's rule). An MTM truck rolls on MTM2's 3 by 4 ft tires.
        let cpu_sonic_pro = spec.autopilot && difficulty == difficulty::PROFESSIONAL && world.sonic_track;
        let evo_spec = match &spec.truck.evo {
            // The player's Garage settings for an Evo vehicle (EVO2_PHYSICS.md 2.2; `setup.evo`).
            Some(e) => evo::apply_evo_garage(e, own.evo.as_ref().map(|g| &g.garage), rules.default_cg_z),
            None => evo::evo_spec_from_mtm2(&evo::Mtm2SpecInput {
                wheel_anchors: spec.truck.spec.anchors.clone(),
                scrape_points: spec.truck.spec.scrape_points.clone(),
                suspension: setup.suspension,
                transfer_setting: setup.transfer_setting,
                difficulty: Some(difficulty),
                grip_k: Some(if cpu_sonic_pro { TIRE_GRIP_K_SONIC_PRO } else { TIRE_GRIP_K }),
            }),
        };
        let is_evo = spec.truck.evo.is_some();
        let tread = (if is_evo { own.evo.and_then(|e| e.tread) } else { None })
            .or(setup.tire_cut.map(f64::from))
            .unwrap_or(if is_evo { 1.0 } else { 0.0 });
        let mut p = evo::create_evo_params(
            &evo_spec,
            rules,
            &evo::EvoGeometry {
                tire_radius_ft: Some(tire.radius_ft.unwrap_or(TRUCK.tire_radius_ft)),
                tire_width_ft: Some(tire.width_ft.unwrap_or(TRUCK.tire_width_ft)),
            },
            &evo::EvoSetup { difficulty: Some(difficulty), cpu: Some(spec.autopilot), auto_shift: setup.auto_shift, tread: Some(tread), ..Default::default() },
        );
        crate::truck_scale::scale_evo(&mut p, world.truck_scale);
        let st = evo::create_evo_truck_state(&spec.start.pos, heading, gear::FIRST, &p);
        let part = EvoPart { safe: st.evo.clone(), state: st.evo, params: p };
        (part.params.base.clone(), st.base, TruckModel::Evo(Box::new(part)))
    } else {
        // `tire`: another game's vehicle rolls on its own tires' size; an MTM truck has none.
        let geometry = spec.truck.spec.geometry();
        let mut params = create_truck_params(&geometry, &setup);
        // A CPR car rests at its ride height on MTM2's softer springs too: its anchors for MTM2's sag.
        if let Some(rest) = &spec.truck.spec.rest_hubs {
            let g = Mtm2TruckGeometry { wheel_anchors: Some(cpr_anchors::cpr_anchors_for_sag(rest, params.sag_ft)), ..geometry };
            params = create_truck_params(&g, &setup);
        } else if let Some(rest) = spec.truck.evo.as_ref().and_then(|e| cpr_anchors::evo_rest_hubs(e, geometry.wheel_anchors.as_deref()?)) {
            // So does a 4x4 Evolution vehicle at 4x42.exe's (OMC only: docs/OPENMTM2_BUGS.md).
            let g = Mtm2TruckGeometry { wheel_anchors: Some(cpr_anchors::cpr_anchors_for_sag(&rest, params.sag_ft)), ..geometry };
            params = create_truck_params(&g, &setup);
        }
        crate::truck_scale::scale_params(&mut params, world.truck_scale);
        let state = create_truck_state(&spec.start.pos, heading, gear::FIRST, Some(&params));
        (params, state, TruckModel::Mtm2)
    };
    // A Spline or Full Map track (CP4's 8 ft drive surface): a start found under the ground is lifted to 6 ft above it.
    if init.fine_ft.is_some() && world.cp4_model {
        let g = world.ground.terrain_ground().height(state.pos[0], state.pos[2]);
        if state.pos[1] < g {
            state.pos[1] = g + 6.0;
        }
    }
    if init.start_on_nearest_segment {
        state.ap.segment = nearest_straight(&world.course, &spec.start.pos, heading);
    }
    // A remote truck is driven by another machine's updates, never by this one.
    let remote = spec.remote;
    let autopilot = !remote && spec.autopilot && (course_len > 0 || summit_race || world.has_extension);
    let human = i == 0 && !autopilot && !remote;
    let recovery = RecoveryContext {
        racing: true,
        player: human,
        autopilot,
        difficulty,
        summit: false,
        drag_gated: false,
        segment: None,
        previous: None,
        others_in_flight: 0.0,
        // The OMTM2 drivers' choice; the MTM2 and EVO drivers keep the game's Professional reset, MTM1's always lifts.
        pro_lift: world.ai_behaviour == AiBehaviour::Omtm2,
        missed_lift: world.ai_behaviour == AiBehaviour::Mtm1,
        cpu_self_right: false,
        face_target: None,
    };
    // Shift gears in automatic (Advanced, OMTM2): the player's box takes LB / RB and the keys.
    if human && world.init_shift_in_auto {
        state.controls.auto_override = true;
    }
    let ai_speed = if autopilot && i > 0 { cpu_ai_speed } else { None };
    let radius = truck_radius(&params);
    let safe = Box::new((state.clone(), None));
    Ok(Truck {
        previous: snapshot(&state, None),
        state,
        params,
        model,
        autopilot,
        remote,
        remote_computer: remote && spec.remote_computer,
        recovery,
        human,
        drag_mode: false,
        ai_speed,
        radius,
        rescued: 0,
        wraps: 0,
        heli_visual: None,
        near: Vec::new(),
        ground_boxes: Vec::new(),
        on_heli_ground: false,
        dmg: Vec::new(),
        snd: TruckSound::default(),
        touch: None,
        safe,
        since_safe: 0,
        ap: None,
        route: None,
        probe_in: 0.0,
        racer_recovery: None,
        cpu_control: None,
        cpu_pace: None,
        pace: None,
        headway: None,
        fallen_for: 0.0,
        lying: 0.0,
        was_sliding: false,
        was_spun: false,
        missed_segment: None,
        flight: None,
        exit: None,
        rumble: None,
        lane: 0,
        front_z: 0.0,
        stage_depth: None,
        launch: None,
        reaction: None,
        drag_done_at: None,
        auto_stage: false,
        ap_level: 0,
        left: false,
        wall_seen: None,
        lead_in: None,
        course_index: 0,
        obstacles: Vec::new(),
        evo_vehicle: spec.truck.evo.is_some(),
        cpr_car: world.physics == PhysicsModel::Cpr && spec.truck.cpr,
        cpr_driver: None,
        cpr_figures: None,
        evo_driver: None,
        evo_seen: None,
        footprint: None,
        last_seq: None,
        last_snap: None,
        blend: None,
        net_bvel: None,
    })
}

// ---- The computer drivers' helpers: what they read of the session, borrowed apart from the trucks ----

/// The inert level boxes by `LIST_CELL_FT` cells, and the others, for `obstaclesFor` (`obstacleCandidates`).
struct ObstacleGrid {
    cells: Vec<Vec<usize>>,
    others: Vec<usize>,
}

struct Env<'a> {
    world: &'a World,
    boxes: &'a [SimBox],
    meta: &'a [BoxMeta],
    reversed: bool,
    obstacle_grid: Option<&'a ObstacleGrid>,
}

impl Env<'_> {
    /// The course a truck drives by: its lane's or lead-in's, or the session's.
    fn course_of(&self, t: &Truck) -> &[CourseSegment] {
        match t.ap {
            Some(ap) => self.world.course_of(ap.course),
            None => &self.world.course,
        }
    }
}

/// A truck's recovery context aimed at its course segment (or segment `i`) when it has one (10.3, `recoveryOf`).
fn recovery_of(env: &Env<'_>, t: &mut Truck, i: Option<usize>) {
    let own = env.course_of(t);
    if own.is_empty() {
        return;
    }
    let i = i.unwrap_or(t.state.ap.segment);
    let n = own.len();
    let rev = env.reversed;
    let wf = env.world.world_ft;
    let lifted = env.world.course_lifted;
    t.recovery.segment = oriented_segment(own, i, rev).map(|s| if lifted { segment_near(&s, &t.state.pos, wf) } else { s });
    let prev = if rev { (i + 1) % n } else { (i + n - 1) % n };
    t.recovery.previous = oriented_segment(own, prev, rev).map(|s| if lifted { segment_near(&s, &t.state.pos, wf) } else { s });
    // CP4 beta 0.55: a righted computer truck faces the course 100 ft on from its nearest point; asked only near rest.
    if t.recovery.cpu_self_right && !t.recovery.player {
        let v = t.state.bvel;
        t.recovery.face_target = if hypot3(v[0], v[1], v[2]) < 1.0 {
            let oriented = oriented_course(own, rev);
            if lifted {
                let aligned = align_course(&oriented, i, &t.state.pos, wf);
                course_look_ahead(&aligned, &t.state.pos, SELF_RIGHT_LOOK_FT, Some(i))
            } else {
                course_look_ahead(&oriented, &t.state.pos, SELF_RIGHT_LOOK_FT, Some(i))
            }
        } else {
            None
        };
    }
}

/// The helicopter for a stuck computer truck, at once (`liftStuck`).
fn lift_stuck(env: &Env<'_>, t: &mut Truck) {
    t.route = None;
    t.state.heli_timer = STUCK_LIMIT_S - 1.0;
    recovery_of(env, t, None);
    let contacts = t.state.contact_count;
    lift_off(&mut t.state, &t.params, &env.world.ground, &t.recovery, contacts);
}

/// The helicopter for a truck, to course segment `segment`, as the race rules lift a truck that missed a checkpoint.
fn lift_to_segment(env: &Env<'_>, t: &mut Truck, segment: usize) -> bool {
    if t.state.heli_timer > 0.0 || t.flight.is_some() {
        return false;
    }
    t.route = None;
    t.state.heli_timer = -6.0;
    recovery_of(env, t, Some(segment));
    let contacts = t.state.contact_count;
    lift_off(&mut t.state, &t.params, &env.world.ground, &t.recovery, contacts);
    t.state.ap.segment = segment;
    true
}

/// A computer truck that just missed a checkpoint: one that drives back through it itself is left to; any other is
/// lifted as the race rules do, toward the segment it was on when it missed (`missedCheckpoint`).
fn missed_checkpoint(env: &Env<'_>, t: &mut Truck, segment: usize) {
    t.missed_segment = Some(segment);
    if t.racer_recovery.as_ref().is_some_and(|r| r.returns) {
        return;
    }
    t.state.heli_timer = -6.0;
    recovery_of(env, t, Some(segment));
    let contacts = t.state.contact_count;
    lift_off(&mut t.state, &t.params, &env.world.ground, &t.recovery, contacts);
}

/// A computer truck that makes no headway calls the helicopter (an addition): it must leave a NO_HEADWAY_FT circle
/// round where it was within `patience` seconds.
fn watch_headway(env: &Env<'_>, t: &mut Truck, patience: f64) {
    let s = &t.state;
    let w = t.headway.get_or_insert(Headway { pos: [s.pos[0], s.pos[2]], time: 0.0 });
    if s.heli_timer > 0.0 || hypot2(s.pos[0] - w.pos[0], s.pos[2] - w.pos[1]) > NO_HEADWAY_FT {
        w.pos = [s.pos[0], s.pos[2]];
        w.time = 0.0;
        return;
    }
    w.time += env.world.step;
    if w.time < patience {
        return;
    }
    w.time = 0.0;
    lift_stuck(env, t);
}

/// Where a computer truck is going: its segment's end, on the course it is taking to its own or its own (`aimOf`).
fn aim_of(env: &Env<'_>, t: &mut Truck) -> Option<[f64; 3]> {
    match t.route {
        Some(r) => {
            if env.world.course_lifted {
                let aligned = align_course(&env.world.routes[r.course], r.segment, &t.state.pos, env.world.world_ft);
                segment_aim(aligned.get(r.segment))
            } else {
                segment_aim(env.world.routes[r.course].get(r.segment))
            }
        }
        None => {
            recovery_of(env, t, None);
            segment_aim(t.recovery.segment.as_ref())
        }
    }
}

/// The level boxes `obstacles_for` looks at: through the grid when the list goes through the chain, else every box.
fn obstacle_candidates(env: &Env<'_>, x: f64, z: f64, reach: f64, out: &mut Vec<usize>) {
    out.clear();
    let Some(g) = env.obstacle_grid else {
        out.extend(0..env.boxes.len());
        return;
    };
    env.world.list_cells.each(x, z, reach, |cell| {
        out.extend_from_slice(&g.cells[cell]);
        false
    });
    // Each once, in the level's order.
    out.sort_unstable();
    out.dedup();
    out.extend_from_slice(&g.others);
    out.sort_unstable();
}

fn build_obstacle_grid(world: &World, boxes: &[SimBox], meta: &[BoxMeta]) -> ObstacleGrid {
    let mut g = ObstacleGrid { cells: vec![Vec::new(); world.list_cells.count()], others: Vec::new() };
    for (i, b) in boxes.iter().enumerate() {
        if meta[i].ghost || meta[i].mesh {
            continue;
        }
        if !meta[i].inert {
            g.others.push(i);
            continue;
        }
        world.list_cells.each(b.pos[0], b.pos[2], b.radius, |cell| {
            g.cells[cell].push(i);
            false
        });
    }
    g
}

/// The scratch `obstacles_for` reuses.
#[derive(Default)]
struct ObstacleScratch {
    candidates: Vec<usize>,
    walls: Vec<usize>,
    seen: Vec<usize>,
    near: Vec<usize>,
}

/// What a computer racer could drive into ahead (game/obstacle-avoid.js): the level's objects it cannot shove, the
/// static walls, the ground boxes that stand up as walls where the course does not run over them, and on meshes their
/// walls and drops (`obstaclesFor`). `still`: only what never moves, and no mesh look.
fn obstacles_for(env: &Env<'_>, t: &Truck, still: bool, out: &mut Vec<Circle>, sc: &mut ObstacleScratch) {
    let s = &t.state;
    let w = env.world;
    out.clear();
    let reach = AVOID.max_look_ft + 40.0;
    obstacle_candidates(env, s.pos[0], s.pos[2], reach, &mut sc.candidates);
    for &i in &sc.candidates {
        let b = &env.boxes[i];
        if env.meta[i].ghost || !box_is_immovable_for(b.mass, t.params.mass_slug) {
            continue;
        }
        // A box the computer trucks never collide with (model-less under MTM2's listing) is not an obstacle to avoid.
        if w.mtm2_listing && !w.solid_for_all && !listed_by_computer_truck(b.box_type, env.meta[i].has_model, w.network_drivers) {
            continue;
        }
        // A mesh is driven on: its walls and drops are looked for below, not its box.
        if env.meta[i].mesh {
            continue;
        }
        // `still`: only what never moves (a moving object, as Castle Nugget's sliding gate, passes).
        if still && env.meta[i].moving {
            continue;
        }
        let (dx, dz) = (w.wrap_delta(b.pos[0] - s.pos[0]), w.wrap_delta(b.pos[2] - s.pos[2]));
        if dx.abs() > reach + b.radius || dz.abs() > reach + b.radius {
            continue;
        }
        box_obstacles(b, out, [s.pos[0] + dx - b.pos[0], s.pos[2] + dz - b.pos[2]]);
    }
    sc.walls.clear();
    w.walls_around(s.pos[0], s.pos[2], reach, &mut sc.walls);
    for &k in &sc.walls {
        if w.wall_tree[k].is_some() || (w.cp4_model && w.wall_cp4_tree[k]) {
            continue;
        }
        let b = &w.walls[k];
        box_obstacles(b, out, [s.pos[0] + w.wrap_delta(b.pos[0] - s.pos[0]) - b.pos[0], s.pos[2] + w.wrap_delta(b.pos[2] - s.pos[2]) - b.pos[2]]);
    }
    let travel = || {
        let (m, b) = (&s.matrix, &s.bvel);
        let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
        let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
        let speed = hypot2(vx, vz);
        let heading = if speed > 5.0 { vx.atan2(vz) } else { s.euler[2] };
        let look = max(AVOID.min_look_ft, min(AVOID.max_look_ft, speed * AVOID.look_s));
        (heading, look)
    };
    if let (Some((ra0, ra1)), false) = (&w.ra, w.course.is_empty()) {
        let (heading, look) = travel();
        let own = env.course_of(t);
        let rev = env.reversed;
        let aligned_own = if w.course_lifted { Some(align_course(own, s.ap.segment, &s.pos, w.world_ft)) } else { None };
        let own_src: &[CourseSegment] = aligned_own.as_deref().unwrap_or(own);
        // At most nine segments: the window, or the whole course when it is that short.
        let mut window: [Option<CourseSegment>; 9] = [None; 9];
        for (slot, k) in window.iter_mut().zip(course_window(own_src.len(), Some(s.ap.segment), 2, 6)) {
            *slot = oriented_segment(own_src, k, rev);
        }
        // On the course's own way: within its width (an arc's as the straights') and some room of a segment's line.
        let on_course = |x: f64, z: f64| {
            window.iter().flatten().any(|seg| {
                let width = match seg {
                    CourseSegment::Straight(st) => st.track_width,
                    CourseSegment::Arc(_) => 16.0,
                };
                spot_on_segment(seg, &[x, 0.0, z]).is_some_and(|spot| spot.distance < width / 2.0 + COURSE_ROOM_FT)
            })
        };
        let layers = GroundBoxLayers { ra0, ra1, step_ft: w.ground_box_step_ft, base_ft: w.ground_box_base_ft, cells: w.world_cells };
        ground_box_walls(&s.pos, heading, look, &layers, on_course, &mut sc.seen, out);
    }
    if let (Some(m), false) = (&w.tri_meshes, still) {
        let (heading, look) = travel();
        let g = &w.ground;
        mesh_obstacles(m, &s.pos, s.pos[1] - AVOID.ride_ft, heading, look, AVOID.half_width_ft + AVOID.margin_ft, &mut sc.near, |x, z| g.height(x, z), out);
    }
}

/// A computer truck keeping control after the autopilot (game/cpu-control.js), and steering clear of what is ahead.
fn keep_control(env: &Env<'_>, t: &mut Truck, sc: &mut ObstacleScratch) {
    if t.cpu_control.is_none() || t.state.heli_timer > 0.0 {
        return;
    }
    let aim = aim_of(env, t);
    let seg = match t.route {
        Some(r) => env.world.routes[r.course].get(r.segment).copied(),
        None => {
            recovery_of(env, t, None);
            t.recovery.segment
        }
    };
    let mut m = t.cpu_control.expect("checked");
    cpu_control_step(&mut m, &mut t.state, env.world.step, aim.as_ref(), segment_curvature(seg.as_ref()));
    let mut obstacles = std::mem::take(&mut t.obstacles);
    obstacles_for(env, t, false, &mut obstacles, sc);
    cpu_avoid_step(&mut m, &mut t.state, &obstacles, aim.as_ref());
    t.obstacles = obstacles;
    t.cpu_control = Some(m);
}

/// The autopilot on the course a truck is taking to its own (game/course-route.js): the game's, on that course's
/// segment; the truck's own segment, which the race rules keep, is left as it was (`driveRoute`).
fn drive_route(env: &Env<'_>, t: &mut Truck) {
    let r = t.route.expect("a route");
    let wf = env.world.world_ft;
    if env.world.course_lifted {
        let h = |x: f64, z: f64| env.world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
        let aligned = align_course(&env.world.routes[r.course], r.segment, &t.state.pos, wf);
        let ctx = AutopilotContext {
            ai_speed: t.ai_speed,
            reversed: r.reversed,
            ..base_ap_context(env.world, &aligned, &h)
        };
        let (keep, passed) = (t.state.ap.segment, t.state.ap.segments_passed);
        t.state.ap.segment = r.segment;
        advance_repair_autopilot_segment(&mut t.state, &ctx, None);
        apply_autopilot(&mut t.state, &t.params, &ctx);
        t.route = Some(Route { segment: t.state.ap.segment, ..r });
        t.state.ap.segment = keep;
        t.state.ap.segments_passed = passed;
        return;
    }
    let h = |x: f64, z: f64| env.world.ap_height(x, z);
    let ctx = AutopilotContext {
        ai_speed: t.ai_speed,
        reversed: r.reversed,
        ..base_ap_context(env.world, &env.world.routes[r.course], &h)
    };
    let (keep, passed) = (t.state.ap.segment, t.state.ap.segments_passed);
    t.state.ap.segment = r.segment;
    advance_autopilot_segment(&mut t.state, &ctx, None);
    apply_autopilot(&mut t.state, &t.params, &ctx);
    t.route = Some(Route { segment: t.state.ap.segment, ..r });
    t.state.ap.segment = keep;
    t.state.ap.segments_passed = passed;
}

/// The session's autopilot context (`apCtx`) on `course`.
fn base_ap_context<'a>(world: &'a World, course: &'a [CourseSegment], height: &'a dyn Fn(f64, f64) -> f64) -> AutopilotContext<'a> {
    AutopilotContext {
        course,
        height,
        dt: world.step,
        frame_dt: world.frame_dt,
        difficulty: world.difficulty,
        sonic_track: world.sonic_track,
        drag_mode: false,
        rules: Some(&world.rules),
        reversed: false,
        place: None,
        rubber_band: false,
        ai_speed: None,
    }
}

/// A computer racer cut off from its course (game/course-route.js): on another course, until it is on its own; off
/// its own with an unmovable obstacle in its way, another course in reach, or the helicopter once it is at the
/// obstacle and stopped. Returns whether it is on another course (`routeStep`).
fn route_step(env: &Env<'_>, t: &mut Truck, sc: &mut ObstacleScratch) -> bool {
    let w = env.world;
    if t.route.is_some() {
        let at = if w.course_lifted { crate::course_route::joined_segment_wrapped(&w.course, &t.state.pos, w.world_ft) } else { crate::course_route::joined_segment(&w.course, &t.state.pos) };
        let Some(at) = at else { return true };
        t.route = None;
        t.state.ap.segment = at;
        recovery_of(env, t, None);
        return false;
    }
    let off = if w.course_lifted { crate::course_route::off_course_wrapped(w.course.get(t.state.ap.segment), &t.state.pos, w.world_ft) } else { crate::course_route::off_course(w.course.get(t.state.ap.segment), &t.state.pos) };
    if !off {
        return false;
    }
    // A look four times a second.
    t.probe_in -= w.step;
    if t.probe_in > 0.0 {
        return false;
    }
    t.probe_in = 0.25;
    let s = &t.state;
    let (m, b) = (&s.matrix, &s.bvel);
    let vx = m[0] * b[0] + m[1] * b[1] + m[2] * b[2];
    let vz = m[6] * b[0] + m[7] * b[1] + m[8] * b[2];
    let speed = hypot2(vx, vz);
    let heading = if speed > 5.0 { vx.atan2(vz) } else { s.euler[2] };
    // On meshes, the height ahead is the drivable surface near the truck's level, not the terrain under the city.
    let y = s.pos[1];
    let height = |x: f64, z: f64| match &w.tri_meshes {
        Some(_) => w.surface_below(x, y + 4.0, z, 60.0).unwrap_or_else(|| w.ground.height(x, z)),
        None => w.ground.height(x, z),
    };
    let mut circles = Vec::new();
    obstacles_for(env, t, true, &mut circles, sc);
    let at = obstacle_ahead(&t.state.pos, heading, Some(&height), &circles);
    let Some(at) = at else { return false };
    let picked = if w.course_lifted { crate::course_route::pick_route_wrapped(&w.routes, &t.state.pos, w.world_ft) } else { crate::course_route::pick_route(&w.routes, &t.state.pos) };
    if let Some((route, segment)) = picked {
        t.route = Some(Route { course: route, segment, reversed: env.reversed });
        t.headway = None;
        return true;
    }
    if at <= CLOSE_FT && speed < STOPPED_FT_S {
        lift_stuck(env, t);
    }
    false
}

/// A computer racer that has dropped off the meshes it races on: more than FALL_FT under the drivable surface at the
/// course line beside it for FALL_S, it is lifted back to its segment (`fellOffCourse`). Meshes only.
fn fell_off_course(env: &Env<'_>, t: &mut Truck) -> bool {
    let w = env.world;
    if w.tri_meshes.is_none() || t.route.is_some() {
        return false;
    }
    let own = env.course_of(t);
    if own.is_empty() {
        return false;
    }
    let s = &t.state;
    let mut best: Option<(f64, f64, f64)> = None;
    for k in course_window(own.len(), Some(s.ap.segment), 2, 3) {
        let seg = oriented_segment(own, k, env.reversed).map(|x| if w.course_lifted { segment_near(&x, &s.pos, w.world_ft) } else { x });
        let Some(CourseSegment::Straight(seg)) = seg else { continue };
        let (dx, dz) = (seg.end[0] - seg.start[0], seg.end[2] - seg.start[2]);
        let l2 = dx * dx + dz * dz;
        if !(l2 > 1e-9) {
            continue;
        }
        let u = min(1.0, max(0.0, ((s.pos[0] - seg.start[0]) * dx + (s.pos[2] - seg.start[2]) * dz) / l2));
        let d = hypot2(seg.start[0] + dx * u - s.pos[0], seg.start[2] + dz * u - s.pos[2]);
        if best.map_or(true, |b| d < b.0) {
            best = Some((d, seg.start[0] + dx * u, seg.start[2] + dz * u));
        }
    }
    // The drivable surface under the course line there, not the straight's own height.
    let fallen = best.is_some_and(|(_, x, z)| s.pos[1] < w.ap_height(x, z) - FALL_FT);
    if !fallen {
        t.fallen_for = 0.0;
        return false;
    }
    if t.fallen_for == 0.0 {
        if let Some(p) = t.cpu_pace.as_mut() {
            cpu_pace_observe(p, PaceObservation { segment: t.state.ap.segment, spin: true, ..Default::default() });
        }
    }
    t.fallen_for += w.step;
    if t.fallen_for < FALL_S {
        return false;
    }
    t.fallen_for = 0.0;
    t.headway = None;
    let seg = t.state.ap.segment;
    lift_to_segment(env, t, seg)
}

/// A computer racer learning its course (game/cpu-pace.js), before the autopilot sets its target (`learnPace`).
/// `missed`: the race holds the truck as having missed its checkpoint.
fn learn_pace(env: &Env<'_>, t: &mut Truck, missed: bool) {
    if t.cpu_pace.is_none() || t.route.is_some() {
        t.pace = Some(1.0);
        return;
    }
    if t.state.heli_timer > 0.0 {
        return;
    }
    let s = &t.state;
    let segment = s.ap.segment;
    let sliding = is_sliding(s);
    // A spin counts with the wheels down: a truck thrown round in the air is not driving too fast.
    let down = s.tires.iter().filter(|w| w.on_ground).count();
    let near_seg = oriented_segment(&env.world.course, segment, env.reversed).map(|x| if env.world.course_lifted { segment_near(&x, &s.pos, env.world.world_ft) } else { x });
    let spun = down >= 3 && is_spun(s, segment_heading(near_seg.as_ref(), &s.pos));
    // Only what happens while the truck drives the course teaches it.
    let driving = !racer_recovering(t.racer_recovery.as_ref()) && !t.cpu_control.is_some_and(|c| c.turn.is_some());
    let m = t.cpu_pace.as_mut().expect("checked");
    if driving {
        cpu_pace_observe(m, PaceObservation { segment, slide: sliding && !t.was_sliding, spin: spun && !t.was_spun, missed });
    }
    t.was_sliding = sliding;
    t.was_spun = spun;
    t.pace = Some(cpu_pace_factor(m, segment, &env.world.course));
}

/// A computer racer's own recovery after the course autopilot (game/racer-recovery.js): while it handles the truck
/// the course's stuck timer is off and it alone calls the helicopter (`recoverRacer`). `missed` the gate the race
/// holds the truck as having missed; `others` the other trucks' positions (not in the air).
fn recover_racer(env: &Env<'_>, t: &mut Truck, missed: Option<MissedGate>, others: &[[f64; 3]], threats: Option<&[Threat]>, sc: &mut ObstacleScratch, keep_course_control: bool) {
    if t.state.heli_timer > 0.0 {
        return;
    }
    if fell_off_course(env, t) {
        return;
    }
    if missed.is_none() {
        route_step(env, t, sc);
    }
    if t.state.heli_timer > 0.0 {
        return;
    }
    let aim = aim_of(env, t);
    let mut r = t.racer_recovery.take().expect("a racer");
    let unsticks = r.unsticks;
    let view = RecoveryView { dt: env.world.step, missed, aim, trucks: if unsticks { Some(others) } else { None }, threats };
    let verdict = racer_recovery_step(&mut r, &mut t.state, &view);
    let own = r.unsticks || racer_recovering(Some(&r));
    t.racer_recovery = Some(r);
    t.recovery.autopilot = !own;
    if own && t.state.heli_timer < 0.0 {
        t.state.heli_timer = 0.0;
    }
    if verdict == Verdict::Course && keep_course_control {
        keep_control(env, t, sc);
    }
    // The helicopter on the way back to a missed gate sets the truck down on the segment it missed it from.
    if verdict == Verdict::Heli {
        t.headway = None;
        match (missed, t.missed_segment) {
            (Some(_), Some(seg)) => {
                lift_to_segment(env, t, seg);
            }
            _ => lift_stuck(env, t),
        }
    } else if own {
        t.headway = None;
    } else {
        watch_headway(env, t, NO_HEADWAY_S);
    }
}

/// The scratch the step's drivers share.
#[derive(Default)]
struct DriverScratch {
    obstacles: ObstacleScratch,
}

#[derive(Clone, Copy)]
struct AheadPoint {
    x: f64,
    z: f64,
    heading: f64,
    speed: f64,
    curv: f64,
    is_arc: f64,
    speed_limit: f64,
}

fn course_seg_span(seg: &CourseSegment) -> f64 {
    match seg {
        CourseSegment::Straight(st) => {
            let (dx, dy, dz) = (st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
            (dx * dx + dy * dy + dz * dz).sqrt().max(1e-3)
        }
        CourseSegment::Arc(a) => (a.radius * crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle).abs()).max(1e-3),
    }
}

fn course_seg_u(seg: &CourseSegment, px: f64, pz: f64) -> f64 {
    match seg {
        CourseSegment::Straight(st) => {
            let (dx, dz) = (st.end[0] - st.start[0], st.end[2] - st.start[2]);
            let l2 = dx * dx + dz * dz;
            if l2 < 1e-9 { 0.0 } else { (((px - st.start[0]) * dx + (pz - st.start[2]) * dz) / l2).clamp(0.0, 1.0) }
        }
        CourseSegment::Arc(a) => {
            let span = crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
            if span.abs() < 1e-9 { 0.0 } else {
                let th = (px - a.centre[0]).atan2(pz - a.centre[2]);
                (crate::cpu_pace::wrap_pi(th - a.entry_angle) / span).clamp(0.0, 1.0)
            }
        }
    }
}

fn sample_course_ahead(course: &[CourseSegment], start_seg: usize, start_u: f64, ahead: f64, line_off: f64) -> Option<AheadPoint> {
    let n = course.len();
    if n == 0 { return None; }
    let mut idx = start_seg % n;
    let mut u = start_u.clamp(0.0, 1.0);
    let mut rem = ahead.max(0.0);
    for _ in 0..(n + 2) {
        let seg = &course[idx];
        let span = course_seg_span(seg);
        let seg_rem = (1.0 - u) * span;
        if rem <= seg_rem + 1e-9 {
            let uu = (u + rem / span).clamp(0.0, 1.0);
            return Some(match seg {
                CourseSegment::Straight(st) => {
                    let (dx, dz) = (st.end[0] - st.start[0], st.end[2] - st.start[2]);
                    let x = st.start[0] + dx * uu;
                    let z = st.start[2] + dz * uu;
                    let limit = if st.ctype == 1 && st.speed_limit >= 10.0 { st.speed_limit } else { f64::INFINITY };
                    AheadPoint { x, z, heading: dx.atan2(dz), speed: st.speed, curv: 0.0, is_arc: 0.0, speed_limit: limit }
                }
                CourseSegment::Arc(a) => {
                    let span_a = crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
                    let sign = if span_a >= 0.0 { 1.0 } else { -1.0 };
                    let ang = a.entry_angle + span_a * uu;
                    let rr = (a.radius - line_off).max(5.0);
                    AheadPoint {
                        x: a.centre[0] + ang.sin() * rr,
                        z: a.centre[2] + ang.cos() * rr,
                        heading: ang + sign * std::f64::consts::FRAC_PI_2,
                        speed: a.speed,
                        curv: sign / a.radius.max(1e-3),
                        is_arc: 1.0,
                        speed_limit: f64::INFINITY,
                    }
                }
            });
        }
        rem -= seg_rem;
        idx = (idx + 1) % n;
        u = 0.0;
        if idx == start_seg % n && rem > 1e-6 {
            // Wrapped past a full lap; keep sampling cyclically but avoid infinite tiny segments.
        }
    }
    // Fallback: current point.
    let seg = &course[start_seg % n];
    sample_course_ahead(course, start_seg % n, 0.5, 0.0, line_off).filter(|_| !matches!(seg, CourseSegment::Arc(_)))
}

/// Local course lookahead hints: pure-pursuit steering toward the course ahead and a braking-aware speed target
/// that scans the upcoming curvature (including sharp joins between straights).
fn course_geometry_hints(course: &[CourseSegment], s: &Mtm2TruckState, w: &World, wf: f64, ground_h: f64, line_off: f64) -> (f64, f64, [f64; 8]) {
    let n = course.len();
    if n == 0 { return (0.0, 0.0, [0.0; 8]); }
    let seg0 = s.ap.segment % n;
    let u0 = course_seg_u(&course[seg0], s.pos[0], s.pos[2]);
    let (px, pz, py, psi) = (s.pos[0], s.pos[2], s.pos[1], s.euler[2]);
    let now = hypot2(s.bvel[0], s.bvel[2]);
    let fdt = 1.0 / 30.0;
    let c = |v: f64, lim: f64| -> f64 { v.clamp(-lim, lim) };
    let wrap = crate::cpu_pace::wrap_pi;
    // Steering: pure pursuit toward the course a distance ahead.
    let ld = (25.0 + now * 0.40).clamp(25.0, 90.0);
    let sp = sample_course_ahead(course, seg0, u0, ld, line_off);
    let (steer_norm, err, dx_look, dz_look) = if let Some(tp) = sp {
        let dx = w.wrap_delta(tp.x - px);
        let dz = w.wrap_delta(tp.z - pz);
        let err = wrap(dx.atan2(dz) - psi);
        let cmd = (22.0 * fdt * err).clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        (cmd / NEURAL_STEER_LIMIT, err, dx, dz)
    } else {
        (0.0, 0.0, 1.0, 0.0)
    };
    // Speed: scan upcoming curvature and limits, with braking distance.
    let mu = (s.tires[0].mu + s.tires[1].mu + s.tires[2].mu + s.tires[3].mu) * 0.25;
    let k_grip = if w.sonic_track && w.difficulty == 2 { 2.0 } else { 1.75 };
    let g = 32.174;
    let vmax = 130.0f64;
    let a_brake = 0.70 * g * mu.max(0.5);
    let ds = 8.0f64;
    let steps = 46usize;
    let mut target = vmax;
    let mut min_v_lim = vmax;
    let mut curv_now = 0.0;
    let mut curv_ld = 0.0;
    let mut look_heading = 0.0;
    if let Some(tp) = sp { look_heading = tp.heading; }
    let _ = (px, py, ground_h, wf);
    for k in 0..=steps {
        let d = k as f64 * ds;
        let Some(s_at) = sample_course_ahead(course, seg0, u0, d, 0.0) else { break };
        let h0 = sample_course_ahead(course, seg0, u0, (d - 8.0).max(0.0), 0.0).map(|q| q.heading).unwrap_or(s_at.heading);
        let h1 = sample_course_ahead(course, seg0, u0, d + 8.0, 0.0).map(|q| q.heading).unwrap_or(s_at.heading);
        let c_eff = wrap(h1 - h0) / 16.0;
        if k == 0 { curv_now = s_at.curv; }
        if (d - ld).abs() < ds * 0.5 { curv_ld = c_eff; }
        let mut v_lim = vmax;
        if s_at.is_arc > 0.5 {
            v_lim = v_lim.min(s_at.speed * (mu / k_grip).max(0.05).sqrt());
        }
        if s_at.speed_limit.is_finite() {
            v_lim = v_lim.min(s_at.speed_limit);
        }
        if c_eff.abs() > 1e-4 {
            let r = 1.0 / c_eff.abs();
            let v_curve = (0.725 * r * g * mu).max(0.0).sqrt();
            v_lim = v_lim.min(v_curve);
        }
        min_v_lim = min_v_lim.min(v_lim);
        let allowed = (v_lim * v_lim + 2.0 * a_brake * d).sqrt();
        target = target.min(allowed);
    }
    if target < 17.0 { target = 17.0; }
    let diag = [
        c(err / 0.7, 3.0),
        err.sin(),
        err.cos(),
        c((target - now) / 60.0, 3.0),
        c(target / now.max(10.0), 3.0),
        c(curv_now * 50.0, 2.5),
        c(curv_ld * 50.0, 2.5),
        c(target / 150.0, 1.5),
    ];
    let _ = (look_heading, dx_look, dz_look, min_v_lim);
    (steer_norm, (target / 150.0).clamp(0.0, 1.25), diag)
}

impl Session {
    /// The autopilot context truck `i` drives by (`apOf`), and whether it sees the other trucks (traffic).
    fn ap_parts(&self, i: usize) -> (CourseRef, bool, bool, Option<f64>, bool) {
        let t = &self.trucks[i];
        let (course, drag_mode, own) = match t.ap {
            Some(ap) => (ap.course, ap.drag_mode, true),
            None => (CourseRef::Main, false, false),
        };
        let traffic = !own && self.trucks.len() > 1;
        let ai_speed = if t.ai_speed.is_none() && t.cpu_pace.is_none() { None } else { Some(t.ai_speed.unwrap_or(1.0) * t.pace.unwrap_or(1.0)) };
        let reversed = if own { false } else { self.reversed };
        (course, drag_mode, traffic, ai_speed, reversed)
    }

    /// The course autopilot for truck `i` (`S.applyAutopilot(t.state, t.params, apOf(t))`), with traffic when its
    /// context has it.
    fn apply_autopilot_of(&mut self, i: usize) {
        let (course, drag_mode, traffic, ai_speed, reversed) = self.ap_parts(i);
        let world = &self.world;
        let wf = world.world_ft;
        if world.course_lifted {
            let h = |x: f64, z: f64| world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
            let t0 = &self.trucks[i];
            let aligned = align_course(world.course_of(course), t0.state.ap.segment, &t0.state.pos, wf);
            let ctx = AutopilotContext { drag_mode, ai_speed, reversed, ..base_ap_context(world, &aligned, &h) };
            if traffic {
                apply_autopilot_traffic(&mut self.trucks, i, &ctx);
            } else {
                let t = &mut self.trucks[i];
                apply_autopilot(&mut t.state, &t.params, &ctx);
            }
        } else {
            let h = |x: f64, z: f64| world.ap_height(x, z);
            let ctx = AutopilotContext { drag_mode, ai_speed, reversed, ..base_ap_context(world, world.course_of(course), &h) };
            if traffic {
                apply_autopilot_traffic(&mut self.trucks, i, &ctx);
            } else {
                let t = &mut self.trucks[i];
                apply_autopilot(&mut t.state, &t.params, &ctx);
            }
        }
    }

    /// The next course segment for truck `i` (`S.advanceAutopilotSegment(t.state, apOf(t))`).
    fn advance_segment_of(&mut self, i: usize) {
        let (course, drag_mode, _, ai_speed, reversed) = self.ap_parts(i);
        let world = &self.world;
        let wf = world.world_ft;
        if world.course_lifted {
            let h = |x: f64, z: f64| world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
            let t0 = &self.trucks[i];
            let aligned = align_course(world.course_of(course), t0.state.ap.segment, &t0.state.pos, wf);
            let ctx = AutopilotContext { drag_mode, ai_speed, reversed, ..base_ap_context(world, &aligned, &h) };
            advance_repair_autopilot_segment(&mut self.trucks[i].state, &ctx, None);
        } else {
            let h = |x: f64, z: f64| world.ap_height(x, z);
            let ctx = AutopilotContext { drag_mode, ai_speed, reversed, ..base_ap_context(world, world.course_of(course), &h) };
            advance_autopilot_segment(&mut self.trucks[i].state, &ctx, None);
        }
    }

    /// One fixed step with the held keys (the player's truck) (`step`).
    pub fn step(&mut self, input: &mut StepInput) {
        let dt = self.world.step;
        // An extension's own key and its menu's choices, kept until a step takes it. Hook: extensions.
        if let Some(a) = input.mode_action.take() {
            self.pending_action = Some(a);
        }
        // Leave and watch: the player's truck races on under the full autopilot, for good.
        if self.pending_action.as_deref() == Some("leave") {
            self.set_autopilot_level(2);
            self.trucks[0].left = true;
            self.pending_action = None;
        }
        // The pit crew (Loose Wheels) is the mutator's, whatever the mode.
        if self.pending_action.as_deref() == Some("pit") && self.mutator.is_some() && self.race.as_ref().map_or(true, race_started) {
            self.pending_action = None;
            self.with_mutator(|m, s| m.action(s, "pit", 0));
        }
        if self.pending_action.is_some() && self.extension.is_some() && self.race.as_ref().map_or(true, race_started) {
            let name = self.pending_action.take().expect("checked");
            self.with_extension(|e, s| e.action(s, &name, 0));
        }
        if self.gold.slew {
            if let Some(slew) = input.slew {
                self.slew_move(&slew);
            }
            if self.keep_previous {
                for t in self.trucks.iter_mut() {
                    t.previous = truck_snapshot(t);
                }
            }
            self.time += dt;
            return;
        }
        if let Some(k) = input.keys {
            self.keys = k;
        }
        // One-shot presses are taken by this step only: a tick that runs two steps must not shift twice.
        if let Some(k) = input.keys.as_mut() {
            k.shift_up = false;
            k.shift_down = false;
            k.drive_mode = false;
        }
        if input.helicopter {
            self.call_helicopter(0);
            input.helicopter = false;
        }
        let joystick = input.joystick;
        let mut sc = DriverScratch::default();
        std::mem::swap(&mut sc.obstacles.candidates, &mut self.scratch_near);

        // The race tick comes first in the game's frame (0x487300): checkpoints, segments, the order.
        if self.race.is_some() {
            self.race_step();
        }
        let go = self.race.as_ref().map_or(true, race_started);
        // CP4's keyframed models move one tick on before the tick's physics, while the race runs (20.3).
        if self.kf_any && self.kf_calls == 0 && go {
            self.pose_keyframed(self.kf_clock + KF_TICK);
        }
        if let (Some(tide), true) = (self.tide.as_mut(), go) {
            self.tide_calls += 1;
            if self.tide_calls >= self.tide_substeps {
                self.tide_calls = 0;
                tide_tick(tide);
                self.world.ground.terrain_ground_mut().water_level_ft = tide_level_ft(tide);
            }
        }
        // Loose Wheels' tick (game/extensions/loose-wheels-session.js).
        if go && self.mutator.is_some() {
            self.with_mutator(|m, s| m.tick(s));
        }
        // The at-rest reset and lift-off run only in the race state, not through the countdown (10.3).
        // In a drag under CP4 beta 0.55's "stay crashed" no truck is racing for the recovery: no reset, stuck count or lift.
        let no_recovery = self.drag_no_recovery();
        // An EVO driver gets itself out (it reverses, or warps back to its line): 4x4 Evolution never rights or lifts a
        // computer vehicle (EVO2_EXE_ANALYSIS.md 11.2, 12.5).
        for t in self.trucks.iter_mut() {
            t.recovery.racing = go && !t.remote && !no_recovery && !(t.autopilot && t.evo_driver.is_some());
        }
        let cp4_net = self.remote_policy == RemotePolicy::Cp4;
        let n = self.trucks.len();
        for i in 0..n {
            if self.trucks[i].remote {
                // Its controls are the last ones it sent; a smoothed truck eases out its error; a CP4 room's is pinned.
                if cp4_net {
                    self.pin_remote(i);
                } else {
                    self.ease_remote(i);
                }
                continue;
            }
            let t = &self.trucks[i];
            if t.autopilot && self.gold.cpu_stopped && i > 0 {
                // Its autopilot off (Z mode's X): no one drives it, so it rolls to a stop where it is.
                let c = &mut self.trucks[i].state.controls;
                c.throttle = 0.0;
                c.steer = 0.0;
                c.rear_steer = 0.0;
                c.brake_front = 0.0;
                c.brake_rear = 0.0;
            } else if t.autopilot {
                self.drive_computer(i, go, &mut sc);
            } else if i == 0 {
                self.drive_player(joystick.as_ref(), input.joystick.is_some() && input.joystick_handbrake, go);
            }
        }
        // The countdown (MONSTER_EXE_ANALYSIS.md 6.1): every truck sits in Park; at the start every truck goes into
        // first.
        if self.drag.is_some() && !go {
            // The player stages their own truck, unless Auto Stage does it for them.
            if self.keys.auto_stage {
                self.trucks[0].auto_stage = true;
            }
            for i in 0..n {
                let drag = self.drag.as_ref().expect("a drag");
                let t = &self.trucks[i];
                let false_start = t.autopilot
                    && t.launch.is_some_and(|l| l < 0.0 && drag.phase == DragPhase::Tree && TREE_S - drag.tree <= -l)
                    && drag.lanes.get(t.lane).is_some_and(|l| l.dq.is_none());
                if false_start {
                    self.apply_autopilot_of(i);
                } else if t.autopilot || (t.auto_stage && drag.lanes.get(t.lane).is_some_and(|l| l.state < 2)) {
                    self.stage(i);
                }
            }
        } else if self.race.is_some() && !go {
            for t in self.trucks.iter_mut() {
                t.state.controls.gear = gear::PARK;
                t.state.controls.brake_front = 1.0;
                t.state.controls.brake_rear = 1.0;
            }
        } else if self.race.is_some() && !self.started {
            self.started = true;
            for t in self.trucks.iter_mut() {
                t.state.controls.gear = gear::FIRST;
            }
        }
        // An extension may hold trucks after the countdown, then release them into first gear.
        if let (Some(e), true) = (self.extension.as_ref(), go) {
            let held: Vec<bool> = (0..n).map(|i| e.held(self, i)).collect();
            for (i, t) in self.trucks.iter_mut().enumerate() {
                let c = &mut t.state.controls;
                if held[i] {
                    c.gear = gear::PARK;
                    c.throttle = 0.0;
                    c.brake_front = 1.0;
                    c.brake_rear = 1.0;
                } else if self.ext_held[i] {
                    c.gear = gear::FIRST;
                }
                self.ext_held[i] = held[i];
            }
        }
        self.keys.shift_up = false;
        self.keys.shift_down = false;
        self.keys.drive_mode = false;
        if let Some(j) = input.joystick.as_mut() {
            j.shift_up = false;
            j.shift_down = false;
        }
        // A vehicle without rear steering under Evo physics: the step zeroes the rear angle the controls set, so zero
        // it before the pose drawn from is taken too, or the rear wheels swing between the two poses every frame.
        for t in self.trucks.iter_mut() {
            if t.model.evo().is_some_and(|p| !p.params.evo.spec.rear_steer) {
                t.state.controls.rear_steer = 0.0;
            }
        }
        if self.keep_previous {
            for t in self.trucks.iter_mut() {
                t.previous = truck_snapshot(t);
            }
        }
        // 4x4 Evolution 2's object paths and the track's script run from the start, as the game's (0x4f3680).
        self.step_script();
        self.step_paths();
        // Moving objects move before the frame's list is built, once the race runs.
        if go {
            let terrain = &self.world.ground.terrain_ground().terrain;
            let snow = self.world.ground.weather() == weather::SNOW;
            let scale = GroundBoxScale { step_ft: self.world.ground_box_step_ft, base_ft: self.world.ground_box_base_ft };
            let ra = self.world.ra.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice()));
            let evo_mesh = self.world.ground.evo_mesh();
            let mut near = Vec::new();
            for &(k, bvel) in &self.moving_objects {
                // 4x4 Evolution 2's CTrain (EVO2_EXE_ANALYSIS.md 5, `0x5519xx`) takes its height from the ground
                // under it: its meshes, and the solid boxes it runs over (FM109's train crosses its valley on the
                // bridge's deck, a collision box, not on the terrain under it). Only surfaces under its bottom, or a
                // step over it to climb onto a deck, count, as a truck's.
                if self.evo_world {
                    let (pos, half) = (self.level_boxes[k].pos, self.level_boxes[k].half);
                    let limit = pos[1] - half[1] + MOVER_STEP_FT;
                    let (x, z) = (pos[0] + bvel[0] * dt, pos[2] + bvel[2] * dt);
                    let cell = std::cell::Cell::new(limit);
                    let below = || cell.get();
                    let ground = match evo_mesh {
                        Some(mesh) => mesh.below(&below).height(x, z),
                        None => self.world.ground.height(x, z),
                    };
                    let w = &self.world;
                    near.clear();
                    w.walls_around(x, z, half[0].hypot(half[2]), &mut near);
                    // Solid scenery only: a tree (`wall_tree`) leans when touched and carries nothing.
                    let deck = near.iter().filter(|&&j| w.wall_tree[j].is_none()).filter_map(|&j| box_top_under(&w.walls[j], x, z, limit)).fold(f64::NEG_INFINITY, f64::max);
                    let b = &mut self.level_boxes[k];
                    let world_ft = terrain.cells as f64 * 32.0;
                    b.pos = [x.rem_euclid(world_ft), ground.max(deck) + half[1], z.rem_euclid(world_ft)];
                } else {
                    step_moving_object(&mut self.level_boxes[k], &bvel, terrain, ra, dt, snow, scale);
                }
                if !self.dirty_flag[k] {
                    self.dirty_flag[k] = true;
                    self.dirty.push(k);
                }
            }
        }
        self.list_boxes();
        // The listed boxes that can move this step; the others' steps and checks below change nothing (`inert`).
        self.stirring.clear();
        if self.world.chain_fast {
            self.stirring.extend_from_slice(&self.chain.listed_live);
        } else {
            let any = self.extension.is_some();
            for &k in &self.listed {
                if !self.box_meta[k].inert || any {
                    self.stirring.push(k);
                }
            }
        }
        if self.before.len() < self.stirring.len() * 6 {
            self.before = vec![0.0; self.stirring.len() * 12];
        }
        for (j, &k) in self.stirring.iter().enumerate() {
            pose_into(&self.level_boxes[k], &mut self.before, j * 6);
        }
        for i in 0..n {
            // The player's helicopter holds the truck still and carries it itself (game/heli-flight.js).
            if self.trucks[i].flight.is_some() {
                self.fly_truck(i);
                continue;
            }
            self.step_truck_physics(i);
        }
        for &k in &self.stirring {
            step_box(&mut self.level_boxes[k], &self.world.ground, dt);
        }
        // The runtimes' loose boxes are stirred after the level's (`stirring` ends with `extraBoxes`).
        for b in self.loose.iter_mut() {
            step_box(&mut b.sim, &self.world.ground, dt);
        }
        self.pair_tests();
        // A truck whose state has blown up is put back as it last stood, at rest (an addition; the game has no such
        // guard).
        for t in self.trucks.iter_mut() {
            if state_is_sane(&t.state) {
                t.since_safe += 1;
                if t.since_safe >= 30 && hypot3(t.state.bvel[0], t.state.bvel[1], t.state.bvel[2]) < 400.0 {
                    t.safe.0.clone_from(&t.state);
                    t.safe.1 = t.heli_visual;
                    match &mut t.model {
                        TruckModel::Evo(p) => p.safe.clone_from(&p.state),
                        TruckModel::Cpr(p) => p.safe.clone_from(&p.state),
                        TruckModel::Mtm2 => {}
                    }
                    t.since_safe = 0;
                }
                continue;
            }
            t.state.clone_from(&t.safe.0);
            t.heli_visual = t.safe.1;
            match &mut t.model {
                TruckModel::Evo(p) => p.state.clone_from(&p.safe),
                TruckModel::Cpr(p) => p.state.clone_from(&p.safe),
                TruckModel::Mtm2 => {}
            }
            t.state.bvel = [0.0; 3];
            t.state.rates = [0.0; 3];
            t.state.ext_force = [0.0; 3];
            t.state.ext_moment = [0.0; 3];
            t.rescued += 1;
        }
        // Each truck's own ground: the wheels meet the same one the hull does.
        for i in 0..n {
            self.post_step_truck_physics(i);
        }
        // The world is a torus: a truck that has left it comes in at the other side; the state it is drawn from goes
        // with it.
        let world_ft = self.world.world_ft;
        for t in self.trucks.iter_mut() {
            let [dx, dz] = wrap_truck(&mut t.state, world_ft);
            if (dx == 0.0 || dx.is_nan()) && (dz == 0.0 || dz.is_nan()) {
                continue;
            }
            t.previous.pos[0] += dx;
            t.previous.pos[2] += dz;
            t.wraps += 1;
        }
        if !self.modern_ramps.is_empty() {
            self.modern_ramp_step();
        }
        if self.world.rules.crash_damage {
            for t in self.trucks.iter_mut() {
                note_hull(t);
            }
        }
        // The parts of the trucks this machine drives, by those contacts (a mode with hit points wears them by its hits).
        self.parts_contacts();
        for j in 0..self.stirring.len() {
            let k = self.stirring[j];
            let b = &mut self.level_boxes[k];
            post_step_box(b, &self.world.ground);
            // A box whose numbers broke is put back, before a truck or a mode's driver meets them.
            keep_box_sane(b, &mut self.box_safe[k]);
            if !posed_as(&self.level_boxes[k], &self.before, j * 6) && !self.dirty_flag[k] {
                self.dirty_flag[k] = true;
                self.dirty.push(k);
            }
        }
        // An extension's own objects are drawn by the extension (they are in its view), not as the level's.
        for b in self.loose.iter_mut() {
            post_step_box(&mut b.sim, &self.world.ground);
            keep_box_sane(&mut b.sim, &mut b.safe);
        }
        self.update_heli_visuals();
        self.time += dt;
        if self.kf_any {
            self.kf_calls += 1;
            if self.kf_calls >= self.tide_substeps {
                self.kf_calls = 0;
                self.kf_tick_end = self.time;
            }
        }
        if self.race.is_some() {
            self.hand_over_finished();
        }
        std::mem::swap(&mut sc.obstacles.candidates, &mut self.scratch_near);
    }
}

/// A cheap fingerprint of a box's pose, to tell which boxes moved: six numbers, into `out` from `k`.
fn pose_into(b: &SimBox, out: &mut [f64], k: usize) {
    out[k] = b.pos[0];
    out[k + 1] = b.pos[1];
    out[k + 2] = b.pos[2];
    out[k + 3] = b.matrix[2];
    out[k + 4] = b.matrix[5];
    out[k + 5] = b.matrix[6];
}

/// Equal as their text is: NaN to NaN, and 0 to -0.
fn same(x: f64, y: f64) -> bool {
    x == y || (x.is_nan() && y.is_nan())
}

/// Whether `b` stands as the fingerprint from `k` says.
fn posed_as(b: &SimBox, out: &[f64], k: usize) -> bool {
    same(out[k], b.pos[0])
        && same(out[k + 1], b.pos[1])
        && same(out[k + 2], b.pos[2])
        && same(out[k + 3], b.matrix[2])
        && same(out[k + 4], b.matrix[5])
        && same(out[k + 5], b.matrix[6])
}

/// The pose a level box goes back to when its numbers break (`box.safe`).
#[derive(Debug, Clone, Copy, Default)]
pub struct BoxSafe {
    pos: [f64; 3],
    matrix: [f64; 9],
    euler: [f64; 3],
    set: bool,
}

/// A level box whose numbers have broken: put back where it last stood, at rest. Keeps a sane box's pose as the one
/// to go back to. Returns whether it was put back (`keepBoxSane`).
pub fn keep_box_sane(b: &mut SimBox, safe: &mut BoxSafe) -> bool {
    if box_is_sane(b) {
        *safe = BoxSafe { pos: b.pos, matrix: b.matrix, euler: b.euler, set: true };
        return false;
    }
    if safe.set {
        b.pos = safe.pos;
        b.matrix = safe.matrix;
        b.euler = safe.euler;
    }
    b.vel = [0.0; 3];
    b.bvel = [0.0; 3];
    b.rates = [0.0; 3];
    b.force = [0.0; 3];
    b.moment = [0.0; 3];
    b.depths = [-9999.0; 8];
    true
}

impl Session {
    /// `race_tick` with each truck's current course segments aligned to the world copy nearest the truck.
    fn race_tick_lifted(&mut self, dt: f64) {
        let world = &self.world;
        let wf = world.world_ft;
        let h = |x: f64, z: f64| world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
        let rev = self.reversed;
        let race = self.race.as_mut().expect("a race");
        if race_started(race) {
            let ap_base = oriented_course(&world.course, rev).into_owned();
            let race_base = oriented_course(&race.course, rev).into_owned();
            for i in 0..race.trucks.len() {
                let t = &mut self.trucks[i];
                let (s, p) = (&mut t.state, &t.params);
                if race.summit.is_none() {
                    test_checkpoint(race, i, s, p, dt, None);
                }
                let cur = s.ap.segment;
                let aligned_oriented = align_course(&ap_base, cur, &s.pos, wf);
                off_course_repick(s, p, &aligned_oriented, race.difficulty, rev);
                let cur = s.ap.segment;
                let aligned_race = align_course(&race_base, cur, &s.pos, wf);
                if let Some(seg) = aligned_race.get(cur) {
                    let eta = segment_eta(s, p, seg, &h);
                    s.ap.eta += (eta - s.ap.eta) * dt * 0.75;
                }
                let aligned_ctx = align_course(&world.course, cur, &s.pos, wf);
                let place = race.trucks[i].place;
                let any_player = race.trucks.iter().any(|o| o.player);
                let player_first = race.trucks.iter().any(|o| o.player && o.place == 1);
                let base = base_ap_context(world, &aligned_ctx, &h);
                let ctx = AutopilotContext {
                    place: Some(place as f64),
                    rubber_band: !race.trucks[i].player && !player_first && any_player,
                    reversed: rev,
                    ..base
                };
                advance_repair_autopilot_segment(s, &ctx, Some(p));
                let cur = s.ap.segment;
                let aligned_progress = align_course(&race_base, cur, &s.pos, wf);
                let progress = segment_progress(s, p, &aligned_progress, race.difficulty);
                s.ap.progress = progress;
                race.trucks[i].progress = progress;
            }
            race_order(race, &self.trucks);
        }
        race.clock += dt;
    }

    /// The race tick and the rules around it (the `if (race)` block of `step`).
    fn race_step(&mut self) {
        let dt = self.world.step;
        let race = self.race.as_mut().expect("a race");
        let laps_before: Vec<u32> = race.trucks.iter().map(|rt| rt.laps).collect();
        // The missed-checkpoint helicopter is decided here, not in the race rules, so a racer can drive back through
        // the gate; the segment each truck was on is the one the rules would lift it toward.
        let segment_before: Vec<usize> = self.trucks.iter().map(|t| t.state.ap.segment).collect();
        // Each truck's recovery context follows its segment, as the rules' own call kept it.
        if race_started(race) && race.summit.is_none() {
            let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: None };
            for t in self.trucks.iter_mut() {
                recovery_of(&env, t, None);
            }
        }
        if self.world.course_lifted && self.drag.is_none() && self.race.as_ref().is_some_and(|r| race_started(r) && r.summit.is_none()) {
            self.race_tick_lifted(dt);
        } else {
            let world = &self.world;
            let h = |x: f64, z: f64| world.ap_height(x, z);
            let course: &[CourseSegment] = if self.drag.is_some() { &[] } else { &world.course };
            let ap = AutopilotContext { reversed: self.reversed, ..base_ap_context(world, course, &h) };
            // The checkpoints judge a mode's small trucks by their full-size hull (crate::truck_scale).
            let scale = world.truck_scale;
            let own: Vec<[f64; 48]> = if scale == 1.0 { Vec::new() } else { self.trucks.iter().map(|t| t.state.points).collect() };
            if scale != 1.0 {
                for t in self.trucks.iter_mut() {
                    t.state.points = crate::truck_scale::full_hull(&t.state.points, &t.params, scale);
                }
            }
            race_tick(self.race.as_mut().expect("a race"), &mut self.trucks, dt, &ap, None);
            for (t, points) in self.trucks.iter_mut().zip(own) {
                t.state.points = points;
            }
        }
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: None };
        let race = self.race.as_ref().expect("a race");
        // A miss stands only once the truck has left the checkpoint's reach without passing it (`miss_hold`, an OMC
        // departure): then a computer truck is lifted or drives back, and the player is warned.
        self.miss_holds.resize(race.trucks.len(), crate::miss_hold::MissHold::Clear);
        for (i, rt) in race.trucks.iter().enumerate() {
            let near = race.checkpoints.get(rt.checkpoint).is_some_and(|cp| {
                let r = truck_radius(&self.trucks[i].params);
                let pos = &self.trucks[i].state.pos;
                match cp.copies.as_deref() {
                    Some(copies) if cp.split != 0 => copies.iter().any(|c| crate::miss_hold::near_checkpoint(pos, &c.detector.pos, c.detector.radius, r)),
                    _ => crate::miss_hold::near_checkpoint(pos, &cp.detector.pos, cp.detector.radius, r),
                }
            });
            let (hold, report) = crate::miss_hold::update_miss_hold(self.miss_holds[i], rt.state == 3, rt.checkpoint, near, segment_before[i]);
            self.miss_holds[i] = hold;
            if let (Some(segment), false) = (report, rt.player) {
                missed_checkpoint(&env, &mut self.trucks[i], segment);
            }
        }
        // The game's `bonusLaps` (0x485afc): a lap closed in first place is a lap led, for the points.
        for (i, rt) in race.trucks.iter().enumerate() {
            if rt.laps > laps_before[i] && rt.place == 1 {
                self.laps_led[i] += 1;
            }
        }
        if self.drag.is_some() {
            self.drag_step();
        }
        if self.cpx_rules.is_some() {
            self.cpx_wall_step();
            self.parallel_step();
            self.lead_in_step();
        }
        // The extension's tick (game/extensions/session-loader.js), once the race has started.
        if self.extension.is_some() && self.race.as_ref().is_some_and(race_started) {
            self.with_extension(|e, s| e.tick(s));
        }
        let race = self.race.as_ref().expect("a race");
        record_crossings(&mut self.crossings, &race.trucks);
    }

    /// One computer truck's driving this step (the `else if (t.autopilot)` branch of `step`).
    fn drive_computer(&mut self, i: usize, go: bool, sc: &mut DriverScratch) {
        if let Some(slot) = self.teacher_controls.get_mut(i) { *slot = None; }
        if let Some(slot) = self.neural_last_features.get_mut(i) { *slot = None; }
        if self.race.is_none() || self.drag.is_some() {
            self.advance_segment_of(i);
        }
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        recovery_of(&env, &mut self.trucks[i], None);
        let lookahead_teacher = std::env::var_os("NN_LOOKAHEAD_TEACHER").is_some();
        if lookahead_teacher && !self.neural_for(i) {
            self.apply_lookahead_driver(i, go);
            return;
        }
        // An extension mode drives its trucks; one that answers false leaves the truck to the course's autopilot (Race
        // & Rumble's racers).
        if go && self.extension.is_some() && self.with_extension(|e, s| e.drive(s, i)) == Some(true) {
            return;
        }
        let cp4 = self.world.cp4_model;
        let dt = self.world.step;
        if go && self.trucks[i].rumble.is_some() {
            self.scratch_positions.clear();
            for (k, o) in self.trucks.iter().enumerate() {
                if k != i && o.state.heli_timer <= 0.0 {
                    self.scratch_positions.push(o.state.pos);
                }
            }
            let zone = &self.race.as_ref().expect("a Rumble").summit.as_ref().expect("a Rumble").zone;
            let t = &mut self.trucks[i];
            let mut driver = t.rumble.take().expect("checked");
            rumble_controls(&mut t.state, &mut driver, zone, &self.scratch_positions, dt, self.rumble_field.as_ref());
            t.rumble = Some(driver);
            return;
        }
        if go && self.drag.is_some() && cp4 && i != 0 && self.cpu_drag_done(i) {
            // CP4 2.0.52.4: after its finish (a disqualified truck's would-be finish) it coasts 1.5 s, then brakes.
            let time = self.time;
            let t = &mut self.trucks[i];
            let c = &mut t.state.controls;
            c.throttle = 0.0;
            let b = if time - t.drag_done_at.unwrap_or(time) >= CPU_FINISH_COAST_S { 1.0 } else { 0.0 };
            c.brake_front = b;
            c.brake_rear = b;
            return;
        }
        if let (true, Some(drag)) = (go, self.drag.as_ref()) {
            let race = self.race.as_ref().expect("a race");
            let t = &self.trucks[i];
            let lane_dq = drag.lanes.get(t.lane).is_some_and(|l| l.dq.is_some());
            if (lane_dq && !cp4) || race.clock - race.start_time < t.reaction.unwrap_or(0.0) {
                // A computer driver's reaction to the green; a disqualified truck stays where it is.
                let c = &mut self.trucks[i].state.controls;
                c.throttle = 0.0;
                c.brake_front = 1.0;
                c.brake_rear = 1.0;
                return;
            }
        }
        // A CPR car's own autopilot (game/cpr-driver.js), and an EVO driver on the track's AI line (game/evo-driver.js).
        if go && self.trucks[i].cpr_driver.is_some() {
            self.cpr_drive(i, false);
            let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
            watch_headway(&env, &mut self.trucks[i], NO_HEADWAY_S);
            return;
        }
        if go && self.trucks[i].evo_driver.is_some() {
            self.evo_drive(i);
            return;
        }
        if go && self.trucks[i].racer_recovery.is_some() {
            let neural = self.neural_for(i);
            let collect_teacher = neural && self.ai_neural_teacher;
            {
                let t = &mut self.trucks[i];
                let mut r = t.racer_recovery.take().expect("checked");
                racer_recovery_before(&mut r, &mut t.state.controls);
                t.racer_recovery = Some(r);
                if !neural || collect_teacher {
                    if let Some(m) = t.cpu_control.as_mut() {
                        cpu_control_before(m, &mut t.state.controls);
                    }
                }
            }
            {
                let missed = self.race.as_ref().is_some_and(|r| self.miss_stands(i) && !r.trucks[i].finished);
                let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
                // Pace observation updates the effective pace, which the neural policy sees as a feature.
                learn_pace(&env, &mut self.trucks[i], missed);
                if !neural || collect_teacher {
                    if self.trucks[i].route.is_some() {
                        drive_route(&env, &mut self.trucks[i]);
                    } else {
                        self.apply_autopilot_of(i);
                    }
                }
            }
            let stands = self.miss_stands(i);
            let missed_gate = self.race.as_ref().and_then(|r| {
                let rt = &r.trucks[i];
                if stands && !rt.finished {
                    r.checkpoints.get(rt.checkpoint).map(|cp| MissedGate { pos: cp.gate.pos, psi: cp.psi, half: cp.gate.half })
                } else {
                    None
                }
            });
            self.scratch_positions.clear();
            for (k, o) in self.trucks.iter().enumerate() {
                if k != i && o.state.heli_timer <= 0.0 {
                    self.scratch_positions.push(o.state.pos);
                }
            }
            let threats = self.extension.as_ref().and_then(|e| e.threats(self, i));
            if collect_teacher {
                // Standard OMC driver labels this student state, then the neural policy takes over the controls.
                let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
                recover_racer(&env, &mut self.trucks[i], missed_gate, &self.scratch_positions, threats.as_deref(), &mut sc.obstacles, true);
                let c = &self.trucks[i].state.controls;
                let target_speed = self.trucks[i].state.ap.target / 150.0;
                // Only label states where the course autopilot is driving; recovery-overridden states would
                // poison the clone with controls the neural path does not own.
                if !racer_recovering(self.trucks[i].racer_recovery.as_ref()) {
                    self.teacher_controls[i] = Some([
                        (c.steer / NEURAL_STEER_LIMIT).clamp(-1.5, 1.5),
                        target_speed.clamp(0.0, 1.25),
                    ]);
                }
                if lookahead_teacher {
                    let (sh, vh) = self.lookahead_teacher_controls(i);
                    self.teacher_controls[i] = Some([sh.clamp(-1.5, 1.5), vh.clamp(0.0, 1.25)]);
                }
                self.apply_neural_driver(i, sc);
                return;
            }
            if neural {
                self.apply_neural_driver(i, sc);
            }
            let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
            // The neural driver has no traffic-pushing behaviour; hide other trucks from the recovery planner so it
            // does not try to shove or turn around them and call the helicopter because of a nearby racer.
            let (others, threats): (&[[f64; 3]], Option<&[Threat]>) = if neural { (&[], None) } else { (&self.scratch_positions, threats.as_deref()) };
            recover_racer(&env, &mut self.trucks[i], missed_gate, others, threats, &mut sc.obstacles, !neural);
            return;
        }
        if go {
            if self.neural_for(i) {
                self.apply_neural_driver(i, sc);
                return;
            }
            let t = &mut self.trucks[i];
            if let Some(m) = t.cpu_control.as_mut() {
                cpu_control_before(m, &mut t.state.controls);
            }
            if self.trucks[i].cpu_pace.is_some() {
                let missed = self.race.as_ref().is_some_and(|r| self.miss_stands(i) && !r.trucks[i].finished);
                let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
                learn_pace(&env, &mut self.trucks[i], missed);
            }
            self.apply_autopilot_of(i);
            let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
            keep_control(&env, &mut self.trucks[i], &mut sc.obstacles);
            // A drag pass: flat out to the finish beam (game/drag-race.js `dragPedals`).
            if let (Some(drag), Some(race)) = (&self.drag, &self.race) {
                let t = &mut self.trucks[i];
                let dq = drag.lanes.get(t.lane).is_some_and(|l| l.dq.is_some());
                if (!race.trucks[i].finished || (cp4 && dq)) && t.state.bvel[2] > 1.0 {
                    let (pitch, slip) = (-t.state.euler[0], t.state.bvel[0].atan2(t.state.bvel[2]));
                    drag_pedals(&mut t.state.controls, pitch, slip);
                }
            }
            // The no-headway helicopter is the OMTM2 drivers' (the games' own check is the speed).
            if (self.world.ai_behaviour == AiBehaviour::Omtm2 || self.drag.is_some()) && !self.drag_no_heli() {
                watch_headway(&env, &mut self.trucks[i], NO_HEADWAY_S);
            }
            return;
        }
        self.trucks[i].state.controls.throttle = 0.0;
    }

    /// Neural-driver feature vector. Fair observable/map information only: ego state, the whole course
    /// ahead resampled uniformly by arc length, the next two checkpoints, a dense egocentric terrain +
    /// ground-box height grid, an obstacle/box clearance grid, wheel grip/contact and the nearest trucks.
    /// The last two entries are nominal geometry hints used only as the residual baseline by the policy.
    pub fn neural_features(&self, i: usize) -> Vec<f64> {
        self.neural_features_with_line(i, None)
    }

    /// Feature vector computed with the neutral (zero-offset) line for teacher/student distillation.
    pub fn neural_features_neutral(&self, i: usize) -> Vec<f64> {
        self.neural_features_with_line(i, Some(0.0))
    }

    /// Feature vector with an explicit line offset for teacher labels on the same state.
    pub fn neural_features_with_line_offset(&self, i: usize, line_offset: f64) -> Vec<f64> {
        self.neural_features_with_line(i, Some(line_offset))
    }

    fn neural_features_with_line(&self, i: usize, line_override: Option<f64>) -> Vec<f64> {
        const COURSE_SAMPLES: usize = 64;
        const COURSE_CHANNELS: usize = 9;
        const GRID_FWD: [f64; 7] = [20.0, 50.0, 100.0, 170.0, 260.0, 380.0, 520.0];
        const GRID_LAT: [f64; 7] = [-160.0, -80.0, -30.0, 0.0, 30.0, 80.0, 160.0];
        let mut f = Vec::with_capacity(1024);
        let Some(t) = self.trucks.get(i) else { return f };
        let s = &t.state;
        let w = &self.world;
        let wf = w.world_ft;
        let (px, py, pz) = (s.pos[0], s.pos[1], s.pos[2]);
        let psi = s.euler[2];
        let (sh, ch) = psi.sin_cos();
        let local = |dx: f64, dz: f64| -> (f64, f64) { (dx * sh + dz * ch, dx * ch - dz * sh) };
        let c = |v: f64, lim: f64| -> f64 { v.clamp(-lim, lim) };
        let clamped = |v: f64, scale: f64, lim: f64| -> f64 { (v / scale).clamp(-lim, lim) };
        let wrap_coord = |v: f64| -> f64 { v.rem_euclid(wf) };
        let wrap_d = |d: f64| -> f64 { wrap_delta_fast(d, wf) };
        // Ego: 20 values.
        let ground_h = w.ap_height(wrap_coord(px), wrap_coord(pz));
        let wheels = s.tires.iter().filter(|t| t.on_ground).count() as f64;
        let mph = hypot2(s.bvel[0], s.bvel[2]) / 100.0;
        // Per-lap progress: keep each lap in the 0..1 range the neural policy was trained on instead of
        // feeding lap-index-dependent values on multi-lap races.
        let progress = self.race.as_ref().map_or(0.0, |r| {
            let rt = &r.trucks[i];
            let n_cp = r.checkpoints.len().max(1);
            ((rt.passed % n_cp) as f64 / n_cp as f64).clamp(0.0, 1.0)
        });
        let clock = self.race.as_ref().map_or(0.0, |r| r.clock);
        f.extend_from_slice(&[
            c(s.bvel[2] / 100.0, 3.0),
            c(s.bvel[0] / 60.0, 3.0),
            c(s.bvel[1] / 40.0, 3.0),
            c(s.rates[2] / 4.0, 3.0),
            c(s.euler[0] / 1.5, 2.0),
            c(s.euler[1] / 1.5, 2.0),
            sh,
            ch,
            wheels / 4.0,
            if s.heli_timer > 0.0 { 1.0 } else { 0.0 },
            c(s.controls.steer / NEURAL_STEER_LIMIT, 2.0),
            c(s.controls.rear_steer / NEURAL_STEER_LIMIT, 2.0),
            0.0,
            0.0,
            c(s.rpm / 8000.0, 2.0),
            c(mph, 2.0),
            c((py - ground_h) / 20.0, 3.0),
            c(clock / 600.0, 2.0),
            progress,
            if t.in_flight() { 1.0 } else { 0.0 },
            // Course/state context observable from the map and truck: segment position, lifted flag, body slip
            // angle and roll rate. No tuned pace/profile data enters the neural inputs.
            c(s.ap.segment as f64 / (self.world.course.len().max(1) as f64), 2.0),
            if w.course_lifted { 1.0 } else { 0.0 },
            c(s.bvel[0].atan2(s.bvel[2].abs().max(1.0)) / 1.5, 2.0),
            c(s.rates[0] / 4.0, 3.0),
        ]);
        // Course copy aligned near the truck when the world is lifted.
        let aligned;
        let course: &[CourseSegment] = if w.course_lifted {
            aligned = align_course(&w.course, s.ap.segment, &s.pos, wf);
            &aligned
        } else {
            &w.course
        };
        let ncourse = course.len();
        let mut steer_hint = 0.0f64;
        let mut speed_hint = 0.0f64;
        // Current-line diagnostics: 8 values (current segment geometry and pure-geometry hints).
        if ncourse > 0 {
            let seg = &course[s.ap.segment % ncourse];
            let now = hypot2(s.bvel[0], s.bvel[2]);
            let mu_avg = s.tires.iter().map(|t| t.mu).sum::<f64>() / 4.0;
            let k_grip = if w.sonic_track && w.difficulty == 2 { 2.0 } else { 1.75 };
            let k_slope = if w.sonic_track && w.difficulty == 2 { 1.0 } else { 0.45 };
            let pace: f64 = 1.0;
            let g_: f64 = 1.0;
            let fdt = 1.0 / 30.0;
            let (sp, ep): ([f64; 3], [f64; 3]) = match seg {
                CourseSegment::Straight(st) => (st.start, st.end),
                CourseSegment::Arc(a) => {
                    let iv = crate::extensions::loose_wheels_core::to_world(&s.matrix, &s.bvel);
                    let l = [px + iv[0] * fdt * 2.0 - a.centre[0], py + iv[1] * fdt * 2.0 - a.centre[1], pz + iv[2] * fdt * 2.0 - a.centre[2]];
                    let ll = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
                    let mut u = if ll == 0.0 { [0.0, 1.0, 0.0] } else { [l[0] / ll, l[1] / ll, l[2] / ll] };
                    let theta = if u[0] != 0.0 && u[2] != 0.0 { u[0].atan2(u[2]) } else { u[0].atan2(u[2]) };
                    let span = crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
                    let f = crate::cpu_pace::wrap_pi(theta - a.entry_angle) / span;
                    if f < 0.0 || f > 1.0 {
                        let ang = if f <= 1.0 { a.entry_angle } else { a.exit_angle };
                        u[0] = ang.sin();
                        u[2] = ang.cos();
                    }
                    let tg: [f64; 3] = if span > 0.0 { [u[2], 0.0, -u[0]] } else { [-u[2], 0.0, u[0]] };
                    let arc_off = line_override.unwrap_or_else(|| self.neural_policy_for(i).or(self.ai_neural.as_ref()).map_or(0.0, |p| p.line_fixed.unwrap_or(p.hint_arc_offset)));
                    let rr = if arc_off == 0.0 { a.radius } else { (a.radius - arc_off).max(10.0) };
                    let pp = [a.centre[0] + rr * u[0], a.centre[1] + rr * u[1], a.centre[2] + rr * u[2]];
                    ([pp[0] - tg[0] * 100.0, pp[1] - tg[1] * 100.0, pp[2] - tg[2] * 100.0],
                     [pp[0] + tg[0] * 100.0, pp[1] + tg[1] * 100.0, pp[2] + tg[2] * 100.0])
                }
            };
            let hs = (ep[0] - sp[0]).atan2(ep[2] - sp[2]);
            let (dx, dz, dy) = (ep[0] - px, ep[2] - pz, ep[1] - ground_h);
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            let b = crate::cpu_pace::wrap_pi(dx.atan2(dz) - hs);
            let e = b.sin() * d;
            let mut corr = if d > 50.0 { (0.02 * e).clamp(-1.0, 1.0).asin() } else { b };
            let cl = if matches!(seg, CourseSegment::Arc(_)) { 0.5 } else { 0.125 };
            corr = corr.clamp(-cl, cl);
            let target_hint = match seg {
                CourseSegment::Arc(a) => {
                    let (rx, rz) = (px - a.centre[0], pz - a.centre[2]);
                    let th = rx.atan2(rz);
                    let h_out = w.ap_height(wrap_coord(a.centre[0] + th.sin() * (a.radius + 5.0)), wrap_coord(a.centre[2] + th.cos() * (a.radius + 5.0)));
                    let h_in = w.ap_height(wrap_coord(a.centre[0] + th.sin() * (a.radius - 5.0)), wrap_coord(a.centre[2] + th.cos() * (a.radius - 5.0)));
                    let b_here = ((h_out - h_in) * 0.1).atan();
                    let mut ratio = (b_here.sin() + b_here.cos() * k_grip) / (a.bank.sin() + a.bank.cos() * k_grip);
                    let wide = hypot2(rx, rz) - a.radius;
                    if wide > 0.0 {
                        let k2 = if w.sonic_track { 0.75 } else { 0.725 };
                        ratio *= ((k2 * wide + a.radius) / a.radius).max(0.0).sqrt().min(1.2);
                    }
                    a.speed * g_.max(0.0).sqrt() * (mu_avg / k_grip).max(0.0).sqrt() * ratio.max(0.1).sqrt()
                }
                CourseSegment::Straight(st) => {
                    let h_e = w.ap_height(wrap_coord(ep[0]), wrap_coord(ep[2]));
                    let (wx, wy, wz) = (ep[0] - px, h_e - py + 6.0, ep[2] - pz);
                    let wl = (wx * wx + wy * wy + wz * wz).sqrt();
                    let wy_u = if wl == 0.0 { 1.0 } else { wy / wl };
                    let decel = 32.174 * wy_u + mu_avg * (1.0 - wy_u * wy_u).max(0.0).sqrt() * k_slope * 32.174;
                    let v0 = st.speed * g_.max(0.0).sqrt();
                    (v0 * v0 + decel * d * 2.0).max(0.0).sqrt() * (mu_avg / k_grip).max(0.0).sqrt()
                }
            };
            let mut target_hint = target_hint.max(17.0);
            if let CourseSegment::Straight(st) = seg {
                if st.ctype == 1 && st.speed_limit >= 10.0 && st.speed_limit < target_hint { target_hint = st.speed_limit; }
            }
            target_hint *= pace;
            speed_hint = (target_hint / 150.0).clamp(0.0, 1.25);
            let err = crate::cpu_pace::wrap_pi(hs - psi + corr);
            let mut sh = 22.0 * fdt * err;
            if e.abs() > 32.0 && !matches!(seg, CourseSegment::Arc(_)) {
                sh *= (e.abs() * 0.03125).min(1.5);
            }
            if d < 30.0 { sh *= d / 30.0; }
            if !matches!(seg, CourseSegment::Arc(_)) {
                sh *= (20.0 / s.bvel[2]).abs().sqrt().min(1.0);
            }
            let sh = sh.clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
            let old_steer = s.controls.steer;
            let blend = (6.66 * w.step).min(1.0);
            let hinted = old_steer + (sh - old_steer) * blend;
            steer_hint = (hinted / NEURAL_STEER_LIMIT).clamp(-1.5, 1.5);
            let rel = crate::cpu_pace::wrap_pi(hs - psi);
            f.extend_from_slice(&[
                c(e / 30.0, 3.0),
                rel.sin(),
                rel.cos(),
                c((target_hint - now) / 60.0, 3.0),
                c(target_hint / now.max(10.0), 3.0),
                c(corr, 1.5),
                c(d / 200.0, 3.0),
                c(target_hint / 150.0, 1.5),
            ]);
        } else {
            f.extend_from_slice(&[0.0; 8]);
        }
        // Whole course ahead: resample the entire lap uniformly by arc length into 64 tokens x 9 channels.
        let mut signature: Vec<f64> = Vec::with_capacity(32);
        let mut course_total = 0.0f64;
        if ncourse > 0 && !w.course_lifted {
            let start_seg = s.ap.segment % ncourse;
            let sc = {
                let mut cache = self.neural_static.borrow_mut();
                if cache.len() != ncourse { cache.clear(); cache.resize_with(ncourse, || None); }
                if cache[start_seg].is_none() {
                    cache[start_seg] = Some(Arc::new(neural_static_segment(&course, w, wf, start_seg)));
                }
                cache[start_seg].clone().unwrap()
            };
            course_total = sc.total;
            for tok in sc.tokens.iter() {
                let relh = crate::cpu_pace::wrap_pi(tok.heading - psi);
                f.extend_from_slice(&[
                    tok.dist,
                    relh.sin(),
                    relh.cos(),
                    tok.speed_n,
                    tok.curv_n,
                    tok.width_n,
                    c((tok.h - ground_h) / 40.0, 2.0),
                    tok.is_arc,
                    tok.bank_n,
                ]);
            }
            signature.extend_from_slice(&sc.sig20);
        } else if ncourse > 0 {
            let span = |seg: &CourseSegment| -> f64 {
                match seg {
                    CourseSegment::Straight(st) => {
                        let (dx, dy, dz) = (st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
                        (dx * dx + dy * dy + dz * dz).sqrt().max(1e-3)
                    }
                    CourseSegment::Arc(a) => (a.radius * crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle).abs()).max(1e-3),
                }
            };
            let mut rel_lens = Vec::with_capacity(ncourse);
            let mut total = 0.0;
            for k in 0..ncourse {
                let idx = (s.ap.segment + k) % ncourse;
                let len = span(&course[idx]);
                rel_lens.push((idx, total, len));
                total += len;
            }
            course_total = total;
            let mut cursor = 0usize;
            let (mut sum_sp, mut sum_sp2, mut max_sp, mut min_sp) = (0.0f64, 0.0f64, f64::NEG_INFINITY, f64::INFINITY);
            let (mut sum_cu, mut max_abs_cu) = (0.0f64, 0.0f64);
            let (mut sum_w, mut min_w, mut max_w) = (0.0f64, f64::INFINITY, f64::NEG_INFINITY);
            let (mut sum_h, mut sum_h2, mut min_h, mut max_h) = (0.0f64, 0.0f64, f64::INFINITY, f64::NEG_INFINITY);
            let (mut sum_b, mut max_abs_b, mut sum_b2) = (0.0f64, 0.0f64, 0.0f64);
            let mut arc_frac = 0.0;
            let mut total_turn = 0.0;
            for k in 0..COURSE_SAMPLES {
                let dist = total * (k as f64 / COURSE_SAMPLES as f64);
                while cursor + 1 < rel_lens.len() && rel_lens[cursor].1 + rel_lens[cursor].2 <= dist { cursor += 1; }
                let (idx, cum, len) = rel_lens[cursor];
                let u = ((dist - cum) / len).clamp(0.0, 1.0);
                let seg = &course[idx];
                let (wx, wz, heading, speed, curv, width, bank, is_arc) = match seg {
                    CourseSegment::Straight(st) => {
                        let (dx, _dy, dz) = (st.end[0] - st.start[0], st.end[1] - st.start[1], st.end[2] - st.start[2]);
                        (st.start[0] + dx * u, st.start[2] + dz * u, dx.atan2(dz), st.speed, 0.0, st.track_width, 0.0, 0.0)
                    }
                    CourseSegment::Arc(a) => {
                        let ang = a.entry_angle + crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) * u;
                        let sign = if crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) >= 0.0 { 1.0 } else { -1.0 };
                        let heading = ang + sign * std::f64::consts::FRAC_PI_2;
                        (a.centre[0] + ang.sin() * a.radius, a.centre[2] + ang.cos() * a.radius, heading, a.speed, sign / a.radius.max(1e-3), 16.0, a.bank, 1.0)
                    }
                };
                let h = w.ap_height(wrap_coord(wx), wrap_coord(wz));
                let relh = crate::cpu_pace::wrap_pi(heading - psi);
                // Circular-invariant map signature accumulators over the whole lap.
                let spn = (speed / 150.0).clamp(-2.0, 2.0);
                sum_sp += spn; sum_sp2 += spn * spn; max_sp = max_sp.max(spn); min_sp = min_sp.min(spn);
                let cun = (curv * 50.0).clamp(-2.5, 2.5);
                sum_cu += cun; max_abs_cu = max_abs_cu.max(cun.abs());
                let wn = width / 32.0;
                sum_w += wn; min_w = min_w.min(wn); max_w = max_w.max(wn);
                let hn = ((h - ground_h) / 40.0).clamp(-2.0, 2.0);
                sum_h += hn; sum_h2 += hn * hn; min_h = min_h.min(hn); max_h = max_h.max(hn);
                let bn = (bank / 1.5).clamp(-1.5, 1.5);
                sum_b += bn; sum_b2 += bn * bn; max_abs_b = max_abs_b.max(bn.abs());
                arc_frac += is_arc;
                total_turn += curv.abs() * len;
                f.extend_from_slice(&[
                    c(dist / total.max(1e-3), 1.0),
                    relh.sin(),
                    relh.cos(),
                    c(speed / 150.0, 2.0),
                    c(curv * 50.0, 2.5),
                    c(width / 32.0, 2.0),
                    c((h - ground_h) / 40.0, 2.0),
                    is_arc,
                    c(bank / 1.5, 1.5),
                ]);
            }
            let _ = (sum_sp, sum_sp2, max_sp, min_sp, sum_cu, max_abs_cu, sum_w, min_w, max_w, sum_h, sum_h2, min_h, max_h, sum_b, max_abs_b, sum_b2, arc_frac, total_turn);
            // Weighted whole-lap map statistics. Computed from the actual segment list, independent of
            // which segment the truck is currently on, so the learned gate is stable through the lap.
            let (mut sw, mut ssp, mut ssp2, mut scub, mut swd, mut sb, mut sb2, mut sh, mut sh2) = (0.0f64,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0);
            let (mut mxsp, mut mnsp, mut mxcu, mut mnwd, mut mxwd, mut mxb) = (f64::NEG_INFINITY,f64::INFINITY,0.0f64,1e9f64,-1e9f64,0.0f64);
            let mut total_curve_len = 0.0;
            for seg in course.iter() {
                let len = span(seg);
                let wt = len / total.max(1e-6);
                let (speed, curv, width, bank, _is_arc, hx, hz) = match seg {
                    CourseSegment::Straight(st) => (st.speed, 0.0, st.track_width, 0.0, 0.0, (st.start[0]+st.end[0])*0.5, (st.start[2]+st.end[2])*0.5),
                    CourseSegment::Arc(a) => {
                        let sign = if crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle) >= 0.0 { 1.0 } else { -1.0 };
                        let mid = a.entry_angle + 0.5 * crate::cpu_pace::wrap_pi(a.exit_angle - a.entry_angle);
                        (a.speed, sign / a.radius.max(1e-3), 16.0, a.bank, 1.0, a.centre[0] + mid.sin()*a.radius, a.centre[2] + mid.cos()*a.radius)
                    }
                };
                let spn = (speed / 150.0).clamp(-2.0, 2.0);
                let cun = (curv * 50.0).clamp(-2.5, 2.5);
                let wn = width / 32.0;
                let bn = (bank / 1.5).clamp(-1.5, 1.5);
                let hh = w.ap_height(wrap_coord(hx), wrap_coord(hz)) / 40.0;
                sw += wt; ssp += spn * wt; ssp2 += spn * spn * wt; mxsp = mxsp.max(spn); mnsp = mnsp.min(spn);
                scub += cun * wt; mxcu = mxcu.max(cun.abs());
                swd += wn * wt; mnwd = mnwd.min(wn); mxwd = mxwd.max(wn);
                sb += bn * wt; sb2 += bn * bn * wt; mxb = mxb.max(bn.abs());
                sh += hh * wt; sh2 += hh * hh * wt;
                total_curve_len += curv.abs() * len;
            }
            let mean_sp = ssp / sw.max(1e-9);
            let std_sp = (ssp2 / sw.max(1e-9) - mean_sp * mean_sp).max(0.0).sqrt();
            let mean_cu = scub / sw.max(1e-9);
            let mean_w = swd / sw.max(1e-9);
            let mean_h = sh / sw.max(1e-9);
            let std_h = (sh2 / sw.max(1e-9) - mean_h * mean_h).max(0.0).sqrt();
            let mean_b = sb / sw.max(1e-9);
            let std_b = (sb2 / sw.max(1e-9) - mean_b * mean_b).max(0.0).sqrt();
            let arc_w = course.iter().zip(course.iter().map(|s| span(s))).filter(|(sg,_)| matches!(sg, CourseSegment::Arc(_))).map(|(_,l)| l).sum::<f64>() / total.max(1e-6);
            signature.extend_from_slice(&[
                c(total / 10000.0, 5.0), c(ncourse as f64 / 120.0, 3.0),
                c(mean_sp, 2.0), c(std_sp, 2.0), c(mxsp, 2.0), c(mnsp, 2.0),
                c(mean_cu, 2.5), c(mxcu, 2.5), c(total_curve_len / 20.0, 3.0),
                c(mean_w, 2.0), c(mnwd, 2.0), c(mxwd, 2.0),
                0.0, c(std_h, 2.0), 0.0, 0.0,
                c(arc_w, 1.0), c(mean_b, 1.5), c(std_b, 1.5), c(mxb, 1.5),
            ]);
        } else {
            f.extend_from_slice(&vec![0.0; COURSE_SAMPLES * COURSE_CHANNELS]);
            signature.extend_from_slice(&[0.0; 20]);
        }
        // Next two checkpoints: 2 x 8 = 16 values.
        let mut cp_written = 0usize;
        if let Some(race) = &self.race {
            let n_cp = race.checkpoints.len();
            if n_cp > 0 {
                let rt = &race.trucks[i];
                let cur = rt.checkpoint.min(n_cp - 1);
                for k in 0..2usize {
                    let cp = &race.checkpoints[(cur + k) % n_cp];
                    let dx = wrap_d(cp.gate.pos[0] - px);
                    let dz = wrap_d(cp.gate.pos[2] - pz);
                    let (lf, lr) = local(dx, dz);
                    let dist = hypot2(dx, dz);
                    let rel_psi = crate::cpu_pace::wrap_pi(cp.psi - psi);
                    let seg_gap = ((cur + k) as f64 / n_cp as f64).clamp(0.0, 1.0);
                    f.extend_from_slice(&[
                        clamped(lf, 300.0, 3.0),
                        clamped(lr, 300.0, 3.0),
                        c(dist / 500.0, 2.0),
                        c(cp.gate.half[0] / 100.0, 2.0),
                        rel_psi.sin(),
                        rel_psi.cos(),
                        seg_gap,
                        c(cp.gate.pos[1].abs() / 500.0, 2.0),
                    ]);
                    cp_written += 1;
                }
            }
        }
        while cp_written < 2 {
            f.extend_from_slice(&[0.0; 8]);
            cp_written += 1;
        }
        // Dense egocentric terrain and ground-box grid: 7 x 7 cells, 2 channels each.
        let (mut th_sum, mut th_sum2, mut th_min, mut th_max) = (0.0f64, 0.0f64, f64::INFINITY, f64::NEG_INFINITY);
        for &df in &GRID_FWD {
            for &dr in &GRID_LAT {
                let wx = wrap_coord(px + sh * df + ch * dr);
                let wz = wrap_coord(pz + ch * df - sh * dr);
                let h = w.ap_height(wx, wz);
                let hn = ((h - py) / 40.0).clamp(-2.0, 2.0);
                th_sum += hn; th_sum2 += hn * hn; th_min = th_min.min(hn); th_max = th_max.max(hn);
                f.push(c((h - py) / 40.0, 2.0));
                let top = w.ground_box_top(wx, wz).map_or(h, |v| v.max(h));
                f.push(c((top - h) / 20.0, 2.0));
            }
        }
        // Obstacle and box clearance grid over the same 7 x 7 map cells.
        let env = Env { world: w, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        let mut sc = ObstacleScratch::default();
        obstacle_candidates(&env, px, pz, 600.0, &mut sc.candidates);
        let mut circles: Vec<Circle> = Vec::new();
        let mut circle_buf: Vec<Circle> = Vec::new();
        for &bi in &sc.candidates {
            if self.box_meta[bi].ghost || self.box_meta[bi].mesh { continue; }
            let b = &self.level_boxes[bi];
            let dx = wrap_d(b.pos[0] - px);
            let dz = wrap_d(b.pos[2] - pz);
            if dx.abs() > 600.0 + b.radius || dz.abs() > 600.0 + b.radius { continue; }
            circle_buf.clear();
            crate::obstacle_avoid::box_obstacles(b, &mut circle_buf, [px + dx - b.pos[0], pz + dz - b.pos[2]]);
            circles.extend_from_slice(&circle_buf);
        }
        let (mut ob_sum, mut ob_min, mut ob_near) = (0.0f64, 2.0f64, 0.0f64);
        for &df in &GRID_FWD {
            for &dr in &GRID_LAT {
                let wx = px + sh * df + ch * dr;
                let wz = pz + ch * df - sh * dr;
                let mut best = 2.0f64;
                for cir in &circles {
                    let dx = wrap_d(cir.pos[0] - wx);
                    let dz = wrap_d(cir.pos[2] - wz);
                    let lim = cir.radius + 200.0;
                    if dx * dx + dz * dz > lim * lim * (1.0 + 1e-12) + 1e-9 { continue; }
                    let d = hypot2(dx, dz) - cir.radius;
                    best = best.min((d.max(0.0) / 100.0).min(2.0));
                }
                ob_sum += best; ob_min = ob_min.min(best); if best < 0.5 { ob_near += 1.0; }
                f.push(best);
            }
        }
        // Tire grip (mu) per wheel: 4 values.
        for tire in &s.tires {
            f.push(c(tire.mu / 1.75, 2.0));
        }
        // Three nearest other trucks: 3 x 5 = 15 values. A policy trained without traffic leaves these zero so
        // nearby trucks cannot feed out-of-distribution values into its control MLP.
        let cfg_policy = self.neural_policy_for(i).or(self.ai_neural.as_ref());
        let use_traffic_features = cfg_policy.is_some_and(|p| p.traffic_features);
        let mut others: Vec<(f64, f64, f64, f64, f64)> = Vec::new();
        if use_traffic_features {
            for (j, o) in self.trucks.iter().enumerate() {
                if j == i { continue; }
                let dx = wrap_d(o.state.pos[0] - px);
                let dz = wrap_d(o.state.pos[2] - pz);
                let (lf, lr) = local(dx, dz);
                let dist = hypot2(lf, lr);
                let rel_f = o.state.bvel[2] - s.bvel[2];
                let rel_r = o.state.bvel[0] - s.bvel[0];
                others.push((dist, lf, lr, rel_f, rel_r));
            }
            others.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        }
        if use_traffic_features {
            for k in 0..3usize {
                if let Some((dist, lf, lr, rel_f, rel_r)) = others.get(k).copied() {
                    if dist <= 110.0 {
                        f.extend_from_slice(&[
                            clamped(lf, 110.0, 3.0),
                            clamped(lr, 110.0, 3.0),
                            c(rel_f / 50.0, 3.0),
                            c(rel_r / 50.0, 3.0),
                            c(dist / 110.0, 2.0),
                        ]);
                    } else {
                        f.extend_from_slice(&[0.0; 5]);
                    }
                } else {
                    f.extend_from_slice(&[0.0; 5]);
                }
            }
        } else {
            f.extend_from_slice(&[0.0; 15]);
        }
        // Per-wheel ground contact: 4 values.
        for tire in &s.tires {
            f.push(if tire.on_ground { 1.0 } else { 0.0 });
        }
        // Nominal geometry hints for the residual baseline stay at fixed indices 794,795.
        f.push(steer_hint.clamp(-1.5, 1.5));
        f.push(speed_hint.clamp(0.0, 1.25));
        // 64 neutral map-observation features for learned off-line/corner-cutting driving (no line or action hints):
        // - 8 bearings relative to the truck x 3 ranges x (obstacle clearance, terrain height delta): 48 values.
        // - 2 upcoming checkpoints x 4 fractions along the straight gate corridor x (clearance, height delta): 16.
        // These are initially zero-weighted in the current policy and are inputs for retraining to discover legal cuts.
        let compute_drivability = cfg_policy.is_none_or(|p| p.drivability_features)
            || std::env::var_os("NN_DRIVABILITY_FEATURES").is_some();
        let driv_start = f.len();
        if !compute_drivability {
            f.extend_from_slice(&[0.0; 64]);
        } else {
            let obs_clearance = |wx: f64, wz: f64| -> f64 {
                let mut best = 2.0f64;
                for cir in &circles {
                    let dx = wrap_d(cir.pos[0] - wx);
                    let dz = wrap_d(cir.pos[2] - wz);
                    let d = hypot2(dx, dz) - cir.radius;
                    best = best.min((d.max(0.0) / 100.0).min(2.0));
                }
                best
            };
            let terrain_delta = |wx: f64, wz: f64| -> f64 {
                let h = w.ap_height(wrap_coord(wx), wrap_coord(wz));
                c((h - ground_h) / 30.0, 2.0)
            };
            const SCAN_DEG: [f64; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];
            const SCAN_RANGE_FT: [f64; 3] = [40.0, 100.0, 200.0];
            for &deg in &SCAN_DEG {
                let ang = psi + deg.to_radians();
                let (sa, ca) = ang.sin_cos();
                for &rng in &SCAN_RANGE_FT {
                    let wx = px + sa * rng;
                    let wz = pz + ca * rng;
                    f.push(obs_clearance(wx, wz));
                    f.push(terrain_delta(wx, wz));
                }
            }
            let mut corridor_written = 0usize;
            if let Some(race) = &self.race {
                let n_cp = race.checkpoints.len();
                if n_cp > 0 {
                    let rt = &race.trucks[i];
                    let cur = rt.checkpoint.min(n_cp - 1);
                    for k in 0..2usize {
                        let cp = &race.checkpoints[(cur + k) % n_cp];
                        let dx = wrap_d(cp.gate.pos[0] - px);
                        let dz = wrap_d(cp.gate.pos[2] - pz);
                        for &frac in &[0.2f64, 0.4, 0.6, 0.8] {
                            let wx = px + dx * frac;
                            let wz = pz + dz * frac;
                            f.push(obs_clearance(wx, wz));
                            f.push(terrain_delta(wx, wz));
                        }
                        corridor_written += 1;
                    }
                }
            }
            while corridor_written < 2 {
                f.extend_from_slice(&[0.0; 8]);
                corridor_written += 1;
            }
        }
        let compute_weather = cfg_policy.is_some_and(|p| p.weather_features)
            || std::env::var_os("NN_WEATHER_FEATURES").is_some();
        if compute_weather {
            // Weather-context inputs (all zero in clear/other uncoupled weathers so those
            // trajectories stay bit-exact): rain/snow interactions with grip and local state.
            let wthr = w.ground.weather();
            let mu_avg = s.tires.iter().map(|t| t.mu).sum::<f64>() / 4.0;
            let mu_n = c(mu_avg / 1.75, 2.0);
            let now_n = c(hypot2(s.bvel[0], s.bvel[2]) / 100.0, 3.0);
            let rain = if wthr == 4 { 1.0 } else { 0.0 };
            let snow = if wthr == 5 { 1.0 } else { 0.0 };
            let signals = [
                1.0, mu_n, speed_hint, steer_hint, now_n,
                c(f.get(29).copied().unwrap_or(0.0), 1.5),
                c(f.get(31).copied().unwrap_or(0.0), 1.5),
                c(f.get(30).copied().unwrap_or(0.0), 1.5),
            ];
            for (j, sig) in signals.iter().enumerate() {
                f[driv_start + j] = rain * *sig;
                f[driv_start + 8 + j] = snow * *sig;
            }
        }
        // Append the rest of the circular-invariant map signature after the expert input slice.
        let th_mean = th_sum / 49.0;
        let th_std = (th_sum2 / 49.0 - th_mean * th_mean).max(0.0).sqrt();
        let cp_n = self.race.as_ref().map_or(0, |r| r.checkpoints.len());
        let cp_half = self.race.as_ref().and_then(|r| r.checkpoints.first()).map_or(0.0, |cp| cp.gate.half[0] / 100.0);
        signature.extend_from_slice(&[
            c(course_total / 10000.0, 5.0),
            c(ncourse as f64 / 120.0, 3.0),
            c(cp_n as f64 / 20.0, 2.0),
            c(cp_half, 2.0),
            c(th_mean, 2.0), c(th_std, 2.0), c(th_min, 2.0), c(th_max, 2.0),
            c(ob_sum / 49.0, 2.0), c(ob_min, 2.0), c(ob_near / 49.0, 2.0),
            // Policies are trained on single-truck map signatures; keep this slot fixed so multi-truck races do
            // not feed an out-of-distribution truck-count value into the control network.
            0.125,
        ]);
        while signature.len() < 32 { signature.push(0.0); }
        signature.truncate(32);
        f.extend_from_slice(&signature);
        f
    }

    /// Refresh truck `i`'s static obstacles before extracting neural features during data collection.
    pub fn refresh_neural_obstacles(&mut self, i: usize) {
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        let mut sc = ObstacleScratch { candidates: Vec::new(), walls: Vec::new(), seen: Vec::new(), near: Vec::new() };
        let mut obs = std::mem::take(&mut self.trucks[i].obstacles);
        obstacles_for(&env, &self.trucks[i], false, &mut obs, &mut sc);
        self.trucks[i].obstacles = obs;
    }

    /// Enable/disable keeping a copy of each truck's last neural feature vector (training only).
    pub fn set_record_neural_features(&mut self, on: bool) {
        self.neural_record_features = on;
    }

    /// Exact feature vector passed to the neural policy for truck `i` this step.
    pub fn last_neural_features(&self, i: usize) -> Option<&[f64]> {
        self.neural_last_features.get(i).and_then(|v| v.as_deref())
    }

    /// Whether a DAgger teacher label was produced for truck `i` this step.
    pub fn neural_teacher_labeled(&self, i: usize) -> bool {
        self.teacher_controls.get(i).is_some_and(|v| v.is_some())
    }

    /// Training label for truck `i`: steering and target speed from the standard driver (or current controls in a
    /// plain teacher run).
    pub fn neural_training_target(&self, i: usize) -> [f64; 2] {
        if let Some(Some(y)) = self.teacher_controls.get(i) {
            return *y;
        }
        let t = &self.trucks[i];
        let target_speed = if t.state.ap.target > 0.0 { t.state.ap.target / 150.0 } else { 0.0 };
        [
            (t.state.controls.steer / NEURAL_STEER_LIMIT).clamp(-1.5, 1.5),
            target_speed.clamp(0.0, 1.25),
        ]
    }

    /// The neural policy assigned to truck `i`, or None for a stock/tuned computer truck.
    fn neural_policy_for(&self, i: usize) -> Option<&NeuralPolicy> {
        if let Some(p) = self.ai_neural_trucks.get(i).and_then(|p| p.as_ref()) {
            return Some(p);
        }
        if self.ai_neural_mask.get(i).copied().unwrap_or(true) {
            self.ai_neural.as_ref()
        } else {
            None
        }
    }

    /// Whether truck `i` uses the neural driver (mask entry, default on, when a policy is set).
    fn neural_for(&self, i: usize) -> bool {
        self.neural_policy_for(i).is_some()
    }

    /// Current simulation clock in seconds (used to line up ai-lab incident telemetry with contacts).
    pub fn sim_time(&self) -> f64 { self.time }

    /// Record truck-truck contact episodes (`TruckContactEvent`) for ai-lab collision metrics.
    pub fn set_record_truck_contacts(&mut self, on: bool) {
        self.contact_record = on;
        if !on {
            self.contact_active.clear();
        }
    }

    /// Drain recorded truck-truck contact episodes, closing any still active.
    pub fn take_truck_contacts(&mut self) -> Vec<TruckContactEvent> {
        if !self.contact_active.is_empty() {
            let active = &mut self.contact_active;
            let events = &mut self.contact_events;
            for (key, ep) in active.drain() {
                events.push(TruckContactEvent {
                    a: key / 4096,
                    b: key % 4096,
                    start_time: ep.start_time,
                    end_time: ep.last_time,
                    steps: ep.steps,
                    peak_closing_ft_s: ep.peak_closing_ft_s,
                    peak_force: ep.peak_force,
                    impulse: ep.impulse,
                    hull: ep.hull,
                    wheels: ep.wheels,
                    pos: ep.pos,
                });
            }
        }
        std::mem::take(&mut self.contact_events)
    }

    /// Geometry hints for truck `i`: (steer normalized to NEURAL_STEER_LIMIT, target speed / 150).
    pub fn lookahead_teacher_controls(&self, i: usize) -> (f64, f64) {
        let w = &self.world;
        if w.course.is_empty() { return (0.0, 0.0); }
        let t = &self.trucks[i];
        let s = &t.state;
        let wf = w.world_ft;
        let h = |x: f64, z: f64| w.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
        let ground_h = h(s.pos[0], s.pos[2]);
        let aligned;
        let course: &[CourseSegment] = if w.course_lifted {
            aligned = align_course(&w.course, s.ap.segment, &s.pos, wf);
            &aligned
        } else {
            &w.course
        };
        let line_off = self.neural_policy_for(i).or(self.ai_neural.as_ref()).map_or(0.0, |p| p.line_fixed.unwrap_or(p.hint_arc_offset));
        let (sh, sp, _) = course_geometry_hints(course, s, w, wf, ground_h, line_off);
        (sh, sp)
    }

    fn apply_lookahead_driver(&mut self, i: usize, go: bool) {
        if !go { return; }
        let (sh, vh) = self.lookahead_teacher_controls(i);
        let w = &self.world;
        let dt = w.step;
        let target = vh * 150.0;
        let t = &mut self.trucks[i];
        let s = &mut t.state;
        let steer_cmd = (sh * NEURAL_STEER_LIMIT - 0.0124 * s.rates[2]).clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        let blend = (6.66 * dt).min(1.0);
        let ws = tire_forward_speed(s, &t.params);
        let u = 0.05 * (target - ws);
        let c = &mut s.controls;
        c.steer += (steer_cmd - c.steer) * blend;
        c.steer = c.steer.clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        c.rear_steer = -c.steer * 0.33;
        if u >= 0.0 {
            c.throttle = u.min(1.0);
            c.brake_front = 0.0;
            c.brake_rear = 0.0;
        } else {
            let brake = (-u).min(1.0);
            c.throttle = 0.0;
            c.brake_front = brake;
            c.brake_rear = brake;
        }
        s.ap.target = target;
    }

    /// Apply the neural policy to truck `i`'s controls (obstacles refreshed first).
    fn apply_neural_driver(&mut self, i: usize, sc: &mut DriverScratch) {
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        let mut obs = std::mem::take(&mut self.trucks[i].obstacles);
        obstacles_for(&env, &self.trucks[i], false, &mut obs, &mut sc.obstacles);
        self.trucks[i].obstacles = obs;
        let feats = self.neural_features(i);
        if self.neural_record_features {
            if let Some(slot) = self.neural_last_features.get_mut(i) { *slot = Some(feats.clone()); }
        }
        let Some(policy) = self.neural_policy_for(i) else { return };
        let (steer_raw, target_speed) = policy.controls_for(&feats);
        let (steer_slew, yaw_damp, speed_gain) = policy.active_actuator(&feats);
        let dt = self.world.step;
        let steer_cmd = (steer_raw - yaw_damp * self.trucks[i].state.rates[2]).clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        let blend = if steer_slew > 0.0 { (steer_slew * dt).min(1.0) } else { 1.0 };
        let t = &mut self.trucks[i];
        let wheel_speed = tire_forward_speed(&t.state, &t.params);
        let u = speed_gain * (target_speed - wheel_speed);
        let c = &mut t.state.controls;
        c.steer += (steer_cmd - c.steer) * blend;
        c.steer = c.steer.clamp(-NEURAL_STEER_LIMIT, NEURAL_STEER_LIMIT);
        c.rear_steer = -c.steer * 0.33;
        if u >= 0.0 {
            c.throttle = u.min(1.0);
            c.brake_front = 0.0;
            c.brake_rear = 0.0;
        } else {
            let brake = (-u).min(1.0);
            c.throttle = 0.0;
            c.brake_front = brake;
            c.brake_rear = brake;
        }
    }

    /// The player's controls this step (the `else if (i === 0)` branch of `step`).
    fn drive_player(&mut self, joystick: Option<&JoystickInput>, joystick_handbrake: bool, go: bool) {
        let w = &self.world;
        let t = &mut self.trucks[0];
        let ctx = ControlContext {
            dt: w.step,
            auto_shift: t.params.auto_shift,
            forward_speed: t.state.bvel[2],
            drag_mode: self.drag.is_some(),
            segments: if self.drag.is_some() { 4.0 } else { 0.0 },
            steering_response: Some(w.steering_response),
            steer_curve_mode: Some(w.steer_curve_mode),
            steer_range: Some(w.steer_range),
            steer_expo: Some(w.steer_expo),
            steer_speed_sens: Some(w.steer_speed_sens),
            difficulty: Some(w.difficulty),
        };
        // The keyboard routine always runs; a joystick then overwrites it (MONSTER_EXE_ANALYSIS.md 7).
        let keys = KeyInput {
            accelerate: self.keys.accelerate,
            brake: self.keys.brake,
            left: self.keys.left,
            right: self.keys.right,
            shift_up: self.keys.shift_up,
            shift_down: self.keys.shift_down,
        };
        apply_keyboard(&mut t.state.controls, &keys, &ctx);
        if let Some(j) = joystick {
            apply_joystick(&mut t.state.controls, j, &ctx);
        }
        if w.cp4_rules_055.low_speed_neutral && matches!(t.model, TruckModel::Mtm2) {
            crate::cp4_shift::refuse_fast_neutral(&mut t.state.controls, t.params.auto_shift, t.state.bvel[2]);
        }
        // An Evolution truck's handbrake: under its own physics the game's (rear brakes locked, rear grip a tenth);
        // under MTM physics the rear brakes locked.
        if t.evo_vehicle {
            let handbrake = self.keys.handbrake || joystick_handbrake;
            match &mut t.model {
                TruckModel::Evo(p) => p.state.handbrake = handbrake,
                _ if handbrake => t.state.controls.brake_rear = 1.0,
                _ => {}
            }
        }
        // The Drive Mode key (0x489a90): the transfer case 2WD, 4WD High, 4WD Low and round, under Evo physics; a
        // vehicle without four-wheel drive (drive_type 0) stays in 2WD.
        if let (true, TruckModel::Evo(p)) = (self.keys.drive_mode, &mut t.model) {
            p.state.transfer = if p.params.evo.spec.drive_type == 0.0 { 0 } else { (p.state.transfer + 1) % 3 };
        }
        if t.cpr_driver.is_some() && go {
            // The CPR aids (CPR_PHYSICS.md 14.3): the autopilot's pedals and a window on the wheel; speed control
            // (Ctrl+T once) works both pedals, as Auto-Throttle.
            let ap = self.cpr_drive(0, true);
            let base = self.world.cpr_player_aids;
            let t = &mut self.trucks[0];
            let aids = if t.ap_level == 1 { CprAidLevel { control: 2, ..base } } else { base };
            apply_cpr_aids(&mut t.state.controls, ap.as_ref(), &aids);
            let turned = if base.spin_correction { spin_correction(&t.state, ap.as_ref()) } else { None };
            if let Some(h) = turned {
                turn_keeping_velocity(&mut t.state, h);
            }
        } else if t.ap_level == 1 && !w.course.is_empty() && go {
            // Speed control only: the autopilot drives the pedals, the player the wheel.
            let (steer, rear) = (t.state.controls.steer, t.state.controls.rear_steer);
            let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: None };
            recovery_of(&env, &mut self.trucks[0], None);
            let world = &self.world;
            let wf = world.world_ft;
            let ctx_course: &[CourseSegment];
            let aligned_storage;
            let h_aligned = |x: f64, z: f64| world.ap_height(x.rem_euclid(wf), z.rem_euclid(wf));
            let h_plain = |x: f64, z: f64| world.ap_height(x, z);
            if world.course_lifted {
                aligned_storage = align_course(&world.course, self.trucks[0].state.ap.segment, &self.trucks[0].state.pos, wf);
                ctx_course = &aligned_storage;
                let ctx = AutopilotContext { reversed: self.reversed, ..base_ap_context(world, ctx_course, &h_aligned) };
                if self.trucks.len() > 1 {
                    apply_autopilot_traffic(&mut self.trucks, 0, &ctx);
                } else {
                    let t = &mut self.trucks[0];
                    apply_autopilot(&mut t.state, &t.params, &ctx);
                }
                let c = &mut self.trucks[0].state.controls;
                c.steer = steer;
                c.rear_steer = rear;
                return;
            }
            let ctx = AutopilotContext { reversed: self.reversed, ..base_ap_context(world, &world.course, &h_plain) };
            if self.trucks.len() > 1 {
                apply_autopilot_traffic(&mut self.trucks, 0, &ctx);
            } else {
                let t = &mut self.trucks[0];
                apply_autopilot(&mut t.state, &t.params, &ctx);
            }
            let c = &mut self.trucks[0].state.controls;
            c.steer = steer;
            c.rear_steer = rear;
        }
    }
}

/// A body point of a truck in the world.
fn world_point(s: &Mtm2TruckState, q: &[f64; 3]) -> [f64; 3] {
    let (m, p) = (&s.matrix, &s.pos);
    [
        p[0] + m[0] * q[0] + m[1] * q[1] + m[2] * q[2],
        p[1] + m[3] * q[0] + m[4] * q[1] + m[5] * q[2],
        p[2] + m[6] * q[0] + m[7] * q[1] + m[8] * q[2],
    ]
}

/// A truck's front tyre, its leading point, in the world (`frontOf`).
fn front_of(t: &Truck) -> [f64; 3] {
    let (m, z) = (&t.state.matrix, t.front_z);
    [t.state.pos[0] + m[2] * z, t.state.pos[1] + m[5] * z, t.state.pos[2] + m[8] * z]
}

/// A truck's front hub, in the world: the hub furthest forward (`hubOf`).
fn hub_of(t: &Truck) -> [f64; 3] {
    let hubs = &t.params.hubs;
    let mut front = hubs[0];
    for h in &hubs[1..] {
        if h[2] > front[2] {
            front = *h;
        }
    }
    world_point(&t.state, &front)
}

impl Session {
    /// Whether a computer truck's drag is done: its finish, or (disqualified) its would-be finish (`cpuDragDone`).
    fn cpu_drag_done(&mut self, i: usize) -> bool {
        if self.trucks[i].drag_done_at.is_some() {
            return true;
        }
        let drag = self.drag.as_ref().expect("a drag");
        let t = &self.trucks[i];
        let finished = self.race.as_ref().is_some_and(|r| r.trucks[i].finished);
        let done = drag.lanes.get(t.lane).is_some_and(|lane| {
            lane.et.is_some() || (lane.dq.is_some() && past_finish(drag, t.lane, &front_of(t))) || (finished && lane.dq.is_none())
        });
        if done {
            self.trucks[i].drag_done_at = Some(self.time);
        }
        done
    }

    /// Staging, before the green (6.4): the truck is driven to the prestage beam, then the stage beam, slowing to a
    /// stop as its front tyre arrives, and held on the brakes there (`stage`).
    fn stage(&mut self, i: usize) {
        let drag = self.drag.as_ref().expect("a drag");
        let t = &mut self.trucks[i];
        let distance = staging_distance(drag, t.lane, &front_of(t), t.stage_depth.unwrap_or(drag_race::STAGE_DEPTH));
        let target = distance.map_or(0.0, stage_speed);
        let v = t.state.bvel[2];
        let heading = drag.stage.heading;
        let c = &mut t.state.controls;
        c.gear = gear::FIRST;
        if target <= 0.0 {
            c.throttle = 0.0;
            c.brake_front = 1.0;
            c.brake_rear = 1.0;
            return;
        }
        c.throttle = max(0.0, min(0.35, (target - v) * 0.5));
        let b = max(0.0, min(1.0, (v - target) * 0.5));
        c.brake_front = b;
        c.brake_rear = b;
        let d = heading - t.state.euler[2];
        let err = d.sin().atan2(d.cos());
        let c = &mut t.state.controls;
        c.steer = max(-0.45, min(0.45, err * 1.5));
        c.rear_steer = rear_steer(c.steer, true);
    }

    /// The drag pass's tick: staging, the tree, the beams, the lanes and the times; at the green the clock starts.
    fn drag_step(&mut self) {
        let sideways_dq = self.world.cp4_rules_055.drag_sideways_dq;
        let drag = self.drag.as_mut().expect("a drag");
        let lanes: Vec<Option<usize>> = (0..drag.lanes.len()).map(|lane| self.trucks.iter().position(|t| t.lane == lane)).collect();
        let views: Vec<Option<DragTruck>> = lanes
            .iter()
            .map(|t| {
                t.map(|k| {
                    let t = &self.trucks[k];
                    DragTruck {
                        front: front_of(t),
                        centre: t.state.pos,
                        reversing: t.state.bvel[2] < -drag_race::REVERSE_SPEED && t.state.contact_count > 0,
                        // The front wheel's hub height, for a new-style drag's height band.
                        hub_y: hub_of(t)[1],
                        // CP4 beta 0.55's sideways rule: the up axis's y under zero, a local truck only.
                        rolled: sideways_dq && !t.remote && t.state.matrix[4] < 0.0,
                    }
                })
            })
            .collect();
        let go = drag_tick(drag, &views, self.world.step);
        let race = self.race.as_mut().expect("a race");
        if go {
            race.start_time = race.clock;
            // The computer drivers' reactions to the green, by difficulty (an addition: the game's launch on the green
            // itself). The JS draws 0 to 0.15 s more from `Math.random`; this port has no randomness and takes its
            // middle (see `DRAG_REACTION_SPREAD_S`).
            let base = match self.world.difficulty {
                0 => 0.55,
                2 => 0.24,
                _ => 0.38,
            };
            for t in self.trucks.iter_mut() {
                t.reaction = Some(t.launch.unwrap_or(if drag.rules == DragRules::Mtm1 { 0.0 } else { base + DRAG_REACTION_SPREAD_S }));
            }
        }
        for (lane, t) in lanes.iter().enumerate() {
            let Some(k) = *t else { continue };
            let rt = &mut race.trucks[k];
            let l = &drag.lanes[lane];
            if rt.finished {
                continue;
            }
            if let Some(et) = l.et {
                // A looped drag: its best lap is the fast lap and the total its run time.
                let laps = if l.lap_times.is_empty() { vec![et] } else { l.lap_times.clone() };
                rt.race_time = et;
                rt.fastest_lap = l.best.unwrap_or(et);
                rt.laps = laps.len() as u32;
                rt.lap_times = laps;
                rt.finished = true;
            } else if l.dq.is_some() || l.rerun {
                rt.finished = true;
            }
        }
        if drag_over(drag) {
            race.over = true;
        }
    }

    /// The walls each of this machine's trucks touched this step (`cpxWallStep`). Drag: the truck is out. Parallel:
    /// a penalty for each armed wall.
    fn cpx_wall_step(&mut self) {
        let Some(grid) = &self.cpx_walls else { return };
        let Some(race) = &self.race else { return };
        if !race_started(race) && self.drag.is_none() {
            return;
        }
        let world_ft = self.world.world_ft;
        let since_ms = js_round((race.clock - race.start_time) * 1000.0);
        let since = race.clock - race.start_time;
        for i in 0..self.trucks.len() {
            let t = &mut self.trucks[i];
            if t.remote || t.state.heli_timer > 0.0 {
                t.wall_seen = None;
                continue;
            }
            let now: Vec<[f64; 3]> = t.params.scrape_points.iter().chain(t.params.hubs.iter()).map(|q| world_point(&t.state, q)).collect();
            let before = t.wall_seen.take().unwrap_or_else(|| now.clone());
            let mut touched = Vec::new();
            for (k, p) in now.iter().enumerate() {
                point_touches(grid, before.get(k).unwrap_or(p), p, &mut touched, |d| wrap_delta(d, world_ft));
            }
            t.wall_seen = Some(now);
            if let Some(drag) = self.drag.as_mut() {
                if !touched.is_empty() {
                    drag_wall_touch(drag, t.lane);
                }
                continue;
            }
            if let Some(p) = self.penalties.as_mut() {
                if !race.trucks[i].finished {
                    let added = p.touch(i, &touched, since_ms);
                    if added != 0.0 {
                        self.penalty_events.push((since, i, p.totals[i]));
                    }
                }
            }
        }
    }

    /// A Parallel race's end: every truck finished, or offline the time-out gone by since the first finish.
    fn parallel_step(&mut self) {
        if !self.parallel {
            return;
        }
        let Some(race) = self.race.as_mut() else { return };
        if !race_started(race) {
            return;
        }
        let since = race.clock - race.start_time;
        if self.first_finish_at.is_none() && race.trucks.iter().any(|rt| rt.finished) {
            self.first_finish_at = Some(since);
        }
        let timeout = self.cpx_timeout.unwrap_or(f64::INFINITY);
        let timed_out = since >= timeout || (!self.world.online && self.first_finish_at.is_some_and(|f| since - f >= timeout));
        if timed_out {
            for rt in race.trucks.iter_mut() {
                if !rt.finished {
                    rt.finished = true;
                    // The JS marks it `dq = "timeout"`, which only its views read.
                }
            }
        }
        if race.trucks.iter().all(|rt| rt.finished) {
            race.over = true;
        }
    }

    /// A lead-in course (COUR first pass only): driven once to its last segment, then the lane's course for good.
    fn lead_in_step(&mut self) {
        for t in self.trucks.iter_mut() {
            let Some(lead) = t.lead_in else { continue };
            if t.state.ap.segment + 1 < lead.length {
                continue;
            }
            t.lead_in = None;
            if let Some(ap) = t.ap.as_mut() {
                ap.course = lead.then;
            }
            let then = self.world.course_of(lead.then);
            t.state.ap.segment = nearest_straight(then, &t.state.pos, t.state.euler[2]);
            t.course_index = lead.then_index;
        }
    }

    /// The player's autopilot level: 0 manual, 1 speed control only, 2 full autopilot (Ctrl+T cycles them).
    fn set_autopilot_level(&mut self, level: u8) -> u8 {
        if self.world.course.is_empty() {
            return self.trucks[0].ap_level;
        }
        let summit = self.race.as_ref().is_some_and(|r| r.summit.is_some());
        let no_recovery = self.drag_no_recovery();
        let p = &mut self.trucks[0];
        p.ap_level = level;
        p.autopilot = level == 2;
        p.human = level != 2;
        // In a Rumble every truck recovers as the player does.
        p.recovery.player = (level != 2 || summit) && !no_recovery;
        p.recovery.autopilot = level == 2 && !summit;
        if let Some(r) = self.race.as_mut() {
            r.trucks[0].player = level != 2;
        }
        level
    }

    /// Slew mode: the simulation stands still and a truck is moved by hand (MONSTER_EXE_ANALYSIS.md 15).
    fn slew_move(&mut self, slew: &Slew) {
        let dt = self.world.step;
        let k = slew.truck.filter(|&k| k < self.trucks.len()).unwrap_or(0);
        let s = &mut self.trucks[k].state;
        let speed = (if slew.fast { 160.0 } else { 40.0 }) * dt;
        let (sin, cos) = (s.euler[2].sin(), s.euler[2].cos());
        s.pos[0] += (sin * slew.forward + cos * slew.right) * speed;
        s.pos[2] += (cos * slew.forward - sin * slew.right) * speed;
        s.pos[1] += slew.up * speed;
        let turn = (if slew.fast { 1.6 } else { 0.6 }) * dt;
        s.euler[2] += slew.yaw * turn;
        s.euler[1] += slew.roll * turn;
        s.euler[0] += slew.pitch * turn;
        euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
        s.prev_pos = s.pos;
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
    }

    /// The player's Helicopter key: at any time once the race runs, the helicopter takes the truck to the nearest
    /// point of the part of the course it has reached; pressed again, it lets go where it is. Every third call brings
    /// the pterodactyl instead (`callHelicopter`).
    fn call_helicopter(&mut self, i: usize) {
        if !self.can_call_helicopter(i) {
            return;
        }
        if self.trucks[i].flight.is_some() {
            self.release_truck(i);
            return;
        }
        self.heli_calls = (self.heli_calls + 1) % 3;
        let flight = self.plan_helicopter(i);
        let t = &mut self.trucks[i];
        t.flight = Some(flight);
        t.state.heli_timer = 1.0;
        t.exit = None;
    }

    fn can_call_helicopter(&self, i: usize) -> bool {
        let t = &self.trucks[i];
        if t.recovery.summit || self.race.as_ref().is_some_and(|r| !race_started(r)) || self.gold.slew || self.drag_no_heli() {
            return false;
        }
        // A second press releases the truck. A negative timer is a pending reset and allows a new call.
        t.flight.is_some() || (t.state.heli_timer <= 0.0 && self.extension.as_ref().and_then(|e| e.heli_allowed(self, i)) != Some(false))
    }

    /// Direct mode only needs the drop, so it skips the obstacle sweep.
    pub fn helicopter_drop(&self) -> Option<[f64; 3]> {
        let t = self.trucks.first()?;
        if let Some(flight) = &t.flight {
            return Some(flight.path.drop);
        }
        self.can_call_helicopter(0).then(|| self.plan_drop(0).path.drop)
    }

    /// OMC's full preview stays locked to the original route during a rescue.
    pub fn helicopter_path(&self) -> Option<RescuePath> {
        let t = self.trucks.first()?;
        if let Some(flight) = &t.flight {
            return Some(flight.path.clone());
        }
        self.can_call_helicopter(0).then(|| self.plan_helicopter(0).path)
    }

    fn plan_drop(&self, i: usize) -> Flight {
        let w = &self.world;
        let t = &self.trucks[i];
        let here = t.state.pos;
        let racing = self.race.as_ref().is_some_and(|r| r.summit.is_none() && race_started(r));
        // An extension may name its own spot (Hockey: the rink's centre).
        let extension_spot = self.extension.as_ref().and_then(|e| e.heli_spot(self, i)).is_some();
        let spot = self.extension.as_ref().and_then(|e| e.heli_spot(self, i)).or_else(|| if racing && w.checkpoint_heli && i == 0 { self.last_checkpoint_spot(i) } else { None })
            .or_else(|| if racing && w.cp4_rules_055.heli_segment_start && i == 0 { self.segment_start_spot(i) } else { None })
            .or_else(|| {
                let driven = oriented_course(&w.course, self.reversed);
                if w.course_lifted {
                    let aligned = align_course(&driven, if racing { t.state.ap.segment } else { 0 }, &here, w.world_ft);
                    nearest_course_spot(&aligned, &here, |x, z, y| w.course_ground(x, z, y), if racing { Some(t.state.ap.segment) } else { None })
                        .map(|s| (s.pos, s.heading))
                } else {
                    nearest_course_spot(&driven, &here, |x, z, y| w.course_ground(x, z, y), if racing { Some(t.state.ap.segment) } else { None })
                        .map(|s| (s.pos, s.heading))
                }
            })
            .unwrap_or(([here[0], w.course_ground(here[0], here[2], here[1]), here[2]], t.state.euler[2]));
        // The rescue sets the truck down 200 ft back along the course behind its nearest point, so it never drops it
        // where it picked it up. An extension, checkpoint or segment-start spot names its own place.
        let spot = if extension_spot || (racing && i == 0 && (w.checkpoint_heli || w.cp4_rules_055.heli_segment_start)) {
            spot
        } else {
            let driven = oriented_course(&w.course, self.reversed);
            course_spot_behind(&driven, &spot.0, RESCUE_BEHIND_FT, |x, z, y| w.course_ground(x, z, y), if racing { Some(t.state.ap.segment) } else { None })
                .map(|s| (s.pos, s.heading))
                .unwrap_or(spot)
        };
        let mut target = spot.0;
        for k in [0, 2] {
            target[k] = here[k] + w.wrap_delta(target[k] - here[k]);
        }
        let mut flight = create_flight(&t.state, target, spot.1, self.heli_calls == 2);
        let drop = &mut flight.path.drop;
        if let Some((lo, hi)) = &w.ra {
            let mut boxes = Vec::new();
            ground_boxes_around(lo, hi, drop[0], drop[2], &mut boxes, w.ground_box_step_ft, w.world_cells, w.ground_box_base_ft)
                .expect("at most nine ground boxes");
            for b in &boxes {
                raise_heli_drop(drop, b, w.world_ft);
            }
        }
        let mut walls = Vec::new();
        w.walls_around(drop[0], drop[2], 0.0, &mut walls);
        for k in walls {
            if w.wall_tree[k].is_none() {
                raise_heli_drop(drop, &w.walls[k], w.world_ft);
            }
        }
        for (b, meta) in self.level_boxes.iter().zip(&self.box_meta) {
            if meta.inert && !meta.ghost && b.shape.is_none() {
                raise_heli_drop(drop, b, w.world_ft);
            }
        }
        flight
    }

    fn plan_helicopter(&self, i: usize) -> Flight {
        let mut flight = self.plan_drop(i);
        flight.response = self.world.heli_response;
        let w = &self.world;
        let t = &self.trucks[i];
        let here = flight.path.start;
        let drop = flight.path.drop;
        // Include the truck and the rotor disc in the horizontal sweep.
        let corridor = RescueCorridor::new(here, drop, t.radius.max(11.0), w.world_ft);
        // Keep a diagonal descent on open ground without climbing 30 feet for a short hop.
        let cruise = if corridor.half == 0.0 { CRUISE_FT } else { (CLEARANCE_FT + corridor.half * 0.5).min(CRUISE_FT) };
        let mut points = vec![[0.5, drop[1] + cruise]];
        corridor.ground_clearance(w, &mut points);
        for (b, tree) in w.walls.iter().zip(&w.wall_tree) {
            if tree.is_none() {
                corridor.include(b, &mut points);
            }
        }
        for (b, meta) in self.level_boxes.iter().zip(&self.box_meta) {
            if !meta.ghost {
                corridor.include(b, &mut points);
            }
        }
        flight.path.fit(points);
        flight
    }

    /// In a drag under CP4 beta 0.55's "stay crashed" (`dragNoRecovery`): no truck is reset, counted as stuck or lifted.
    fn drag_no_recovery(&self) -> bool {
        self.drag.is_some() && self.world.cp4_rules_055.drag_stay_crashed
    }

    /// No helicopter at all in this drag (`dragNoHeli`): CP4 beta 0.55's rule, or "stay crashed", which implies it.
    fn drag_no_heli(&self) -> bool {
        self.drag.is_some() && (self.world.cp4_rules_055.drag_no_heli || self.world.cp4_rules_055.drag_stay_crashed)
    }

    /// CP4 beta 0.55's Helicopter to the segment start (`segmentStartSpot`): where the game's own helicopter takes a
    /// computer truck (`lift_off`): a straight's start facing along it, or an arc's entry facing along the straight
    /// before it. None without a course.
    fn segment_start_spot(&self, i: usize) -> Option<([f64; 3], f64)> {
        let t = &self.trucks[i];
        let env = Env { world: &self.world, boxes: &self.level_boxes, meta: &self.box_meta, reversed: self.reversed, obstacle_grid: self.obstacle_grid.as_ref() };
        let own = env.course_of(t);
        if own.is_empty() {
            return None;
        }
        let n = own.len();
        let k = t.state.ap.segment % n;
        let prev = if self.reversed { (k + 1) % n } else { (k + n - 1) % n };
        let wf = self.world.world_ft;
        let near = |s: CourseSegment| if self.world.course_lifted { segment_near(&s, &t.state.pos, wf) } else { s };
        let cur = near(oriented_segment(own, k, self.reversed)?);
        let (at, heading) = match cur {
            CourseSegment::Straight(st) => (st.start, (st.end[0] - st.start[0]).atan2(st.end[2] - st.start[2])),
            CourseSegment::Arc(a) => {
                let at = [a.centre[0] + a.entry_angle.sin() * a.radius, a.centre[1], a.centre[2] + a.entry_angle.cos() * a.radius];
                let heading = match oriented_segment(own, prev, self.reversed).map(near) {
                    Some(CourseSegment::Straight(pv)) => (pv.end[0] - pv.start[0]).atan2(pv.end[2] - pv.start[2]),
                    _ => t.state.euler[2],
                };
                (at, heading)
            }
        };
        Some(([at[0], self.world.course_ground(at[0], at[2], at[1]), at[2]], heading))
    }

    /// 4x4 Evolution 2's H key: 32 ft behind the last checkpoint passed, facing along it; None before the first.
    fn last_checkpoint_spot(&self, i: usize) -> Option<([f64; 3], f64)> {
        let race = self.race.as_ref()?;
        let rt = race.trucks.get(i)?;
        let n = race.checkpoints.len();
        if n == 0 || (rt.checkpoint == 0 && rt.laps == 0) {
            return None;
        }
        let cp = &race.checkpoints[(rt.checkpoint + n - 1) % n];
        let heading = cp.psi;
        let (x, z) = (cp.gate.pos[0] - heading.sin() * 32.0, cp.gate.pos[2] - heading.cos() * 32.0);
        Some(([x, self.world.course_ground(x, z, cp.gate.pos[1]), z], heading))
    }

    /// One step of the player's helicopter: the truck frozen and carried (`flyTruck`).
    fn fly_truck(&mut self, i: usize) {
        let dt = self.world.step;
        let w = &self.world;
        let t = &mut self.trucks[i];
        let s = &mut t.state;
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
        s.heli_timer = 1.0;
        for tire in s.tires.iter_mut() {
            tire.on_ground = false;
        }
        let mut f = t.flight.take().expect("a flight");
        let done = step_flight(&mut f, s, dt, |x, z, y| w.flight_ground(x, z, y));
        euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
        s.prev_pos = s.pos;
        t.heli_visual = Some(flight_visual(&f, s));
        t.flight = Some(f);
        if done {
            self.release_truck(i);
        }
    }

    fn release_truck(&mut self, i: usize) {
        let t = &mut self.trucks[i];
        let f = t.flight.take().expect("a flight");
        let s = &mut t.state;
        let exit = Exit { t: 0.0, pos: s.pos, heading: s.euler[2], teryl: f.teryl };
        s.heli_timer = 0.0;
        s.hover = 0.0;
        s.bvel = [0.0; 3];
        s.rates = [0.0; 3];
        s.depths = [-9999.0; 16];
        t.heli_visual = depart_visual(&exit);
        t.exit = Some(exit);
    }

    /// The helicopter drawn for each truck: the player's own flight or departure, the game's flight for the others.
    fn update_heli_visuals(&mut self) {
        let dt = self.world.step;
        for t in self.trucks.iter_mut() {
            if let Some(exit) = t.exit.as_mut() {
                exit.t += dt;
                t.heli_visual = depart_visual(exit);
                if t.heli_visual.is_none() {
                    t.exit = None;
                }
            } else if t.flight.is_none() {
                t.heli_visual = timer_visual(t.state.heli_timer, &t.state.pos, t.state.euler[2]);
            }
            if let Some(heli) = &mut t.heli_visual {
                let [x, _, z] = heli.pos;
                heli.clear_water(self.world.ground.terrain_ground().water_level_at(x, z));
            }
        }
    }

    /// Finished trucks go on autopilot (MTM2_PHYSICS.md 14.24); the player's too.
    /// Pose every keyframed shape at `clock` (16.16 s; `poseKeyframed`).
    fn pose_keyframed(&mut self, clock: f64) {
        self.kf_clock = clock;
        for shape in &self.kf_shapes {
            pose_keyframed_shape(shape, clock);
        }
    }

    fn hand_over_finished(&mut self) {
        let race = self.race.as_ref().expect("a race");
        let has_course = !self.world.course.is_empty();
        for (i, rt) in race.trucks.iter().enumerate() {
            let t = &mut self.trucks[i];
            if !rt.finished || t.autopilot || t.remote || !has_course {
                continue;
            }
            t.autopilot = true;
            t.human = false;
            t.recovery.player = false;
            t.recovery.autopilot = true;
        }
    }

    /// A player's truck lying on its hull on a mesh is at rest (the port's own rule, for tracks built of meshes).
    fn reset_lying(&mut self, i: usize) {
        let dt = self.world.step;
        let t = &mut self.trucks[i];
        let s = &mut t.state;
        let lying = t.recovery.player && s.heli_timer < 0.0 && s.tires.iter().all(|w| !w.on_ground);
        if !lying || hypot3(s.bvel[0], s.bvel[1], s.bvel[2]) >= LYING_FT_S {
            t.lying = 0.0;
            return;
        }
        t.lying += dt;
        if t.lying >= LYING_S && reset_truck(s, &t.recovery, 1) {
            t.lying = 0.0;
        }
    }

    /// Truck `i`'s step: its model's (`Cp.stepCprTruck` for a CPR car under CPR physics, `E.stepEvoTruck` under
    /// Evo physics, `S.stepTruck` otherwise), on its own ground.
    ///
    /// On 4x4 Evolution's mesh ground a truck's ground is the meshes at or below a foot under its origin, read at
    /// every query (`meshGround.below(() => state.pos[1] - 1)`). Rust cannot read the state the step is changing, so
    /// the height is the one the step starts from, which every query of the Evo step sees until it moves the truck;
    /// the contact probe after the move (the step's last act, `probe_contacts`) is then made again at the new height,
    /// which is what the JS's probe saw.
    fn step_truck_physics(&mut self, i: usize) {
        let dt = self.world.step;
        // An extension's `afterTruckStep`, then Loose Wheels'.
        if self.extension.is_some() {
            self.with_extension(|e, s| e.after_truck_step(s, i));
        }
        if self.mutator.is_some() {
            self.with_mutator(|m, s| m.after_truck_step(s, i));
        }
        let lost = self.lost_wheels_of(i);
        let w = &self.world;
        let t = &mut self.trucks[i];
        let reference = heli_reference(t);
        let heli_active = w.has_heli_ground();
        if heli_active {
            let flying = t.state.heli_timer > 0.0;
            // A lift just begun (`lift_off`) set its hover over the session's ground, the bare terrain under the
            // meshes and ground boxes: from now on it is carried over the helicopter's (`HeliGround`), so the hover is
            // made over that, and a truck inside or under the ground there is set over it (`lift_off`'s own rule for a
            // truck under its ground). OMC, user 2026-12-18.
            if flying && !t.on_heli_ground && t.state.hover > 0.0 {
                let heli = HeliGround { world: w, reference, carried: t.state.pos[1] };
                let hover = t.state.pos[1] - heli.height(t.state.pos[0], t.state.pos[2]);
                t.state.hover = if hover < 0.0 { truck_radius(&t.params) * 2.0 } else { hover };
            }
            t.on_heli_ground = flying;
        }
        let drop = mesh_limit_drop(&t.params.hubs);
        let limit = std::cell::Cell::new(t.state.pos[1] - drop);
        let below = || limit.get();
        let (heli, view);
        let base: &dyn Mtm2Ground = match (t.on_heli_ground, w.ground.evo_mesh()) {
            (true, _) if heli_active => {
                heli = HeliGround { world: w, reference, carried: t.state.pos[1] };
                &heli
            }
            (_, Some(mesh)) => {
                view = mesh.below(&below);
                &view
            }
            _ => &w.ground,
        };
        // Hockey's trucks feel the rink's ground (`extensionSessionGround`), the helicopter's over it too; not 4x4
        // Evolution's meshes, which are their own (`meshGround.below`).
        let rink;
        let base: &dyn Mtm2Ground = if w.rink_ground && w.ground.evo_mesh().is_none() {
            rink = crate::extensions::hockey::RinkGround { base, meshes: w.ground.surface_boxes() };
            &rink
        } else {
            base
        };
        // A truck that has lost wheels drives on the ground that hides them (combat-ground.js); each probe tells it the
        // truck's pose then (`at_pose`), from the one the step starts from (its matrix made from the angles, as the
        // step does).
        let lost_ground;
        let ground: &dyn Mtm2Ground = match &lost {
            Some(l) => {
                let mut m = [0.0; 9];
                euler_to_matrix(t.state.euler[0], t.state.euler[1], t.state.euler[2], &mut m);
                lost_ground = crate::extensions::combat_ground::LostWheelGround::new(base, &t.state.pos, &m, &t.params, l);
                &lost_ground
            }
            None => base,
        };
        let ctx = StepContext {
            ground,
            human: t.human,
            difficulty: w.difficulty,
            sonic_track: w.sonic_track,
            drag_mode: t.drag_mode,
            ai_speed: t.ai_speed,
            recovery: Some(t.recovery),
            online: w.online,
            // In a drag only CP4's classic drag AI grips harder, and since beta 0.54 it drives only online and on a
            // version 6 (.SI3) world.
            v6_world: w.v6_world,
            dry_on_objects: true,
        };
        match &mut t.model {
            TruckModel::Cpr(p) => {
                let mut s = CprTruckState { base: t.state.clone(), cpr: p.state.clone() };
                cpr::step_cpr_truck(&mut s, &p.params, &ctx, dt);
                t.state = s.base;
                p.state = s.cpr;
            }
            TruckModel::Evo(p) => {
                let flying = t.state.heli_timer > 0.0;
                let mut s = EvoTruckState { base: t.state.clone(), evo: p.state.clone() };
                evo::step_evo_truck(&mut s, &p.params, &ctx, dt);
                t.state = s.base;
                p.state = s.evo;
                if !flying && w.ground.evo_mesh().is_some() {
                    limit.set(t.state.pos[1] - drop);
                    probe_contacts(&mut t.state, &t.params, ground);
                }
            }
            TruckModel::Mtm2 => {
                step_truck(&mut t.state, &t.params, &ctx, dt);
            }
        }
        if w.tri_meshes.is_some() {
            self.reset_lying(i);
        }
        let t = &mut self.trucks[i];
        t.snd.impact = max(t.snd.impact, t.state.impact_force);
        // The bump stops' jolt, for a gamepad's rumble; only the MTM2 model reports it.
        t.snd.bottoming = max(t.snd.bottoming, t.state.bottoming);
        t.snd.splash = t.snd.splash || t.state.splash;
    }

    /// CP4 beta 0.55's modern ramps, once a physics tick after the contacts: with CP4's 10 ms substeps, once every
    /// `tide_substeps` steps.
    fn modern_ramp_step(&mut self) {
        self.modern_calls += 1;
        if self.modern_calls < self.tide_substeps {
            return;
        }
        self.modern_calls = 0;
        let w = &self.world;
        let dt = w.step * self.tide_substeps as f64;
        for (t, m) in self.trucks.iter_mut().zip(&mut self.modern_ramps) {
            // A remote truck's flight is its owner's; a helicopter carries a lifted one. The Evo and CART models have
            // their own state.
            if t.remote || t.flight.is_some() || t.state.heli_timer > 0.0 || !matches!(t.model, TruckModel::Mtm2) {
                *m = ModernRampState::default();
                continue;
            }
            step_modern_ramps(m, &mut t.state, &t.params, &w.all_ramps, |x, z| w.ground.height(x, z), dt, w.world_ft);
        }
    }

    /// Truck `i`'s post-step, on the ground its step had (on 4x4 Evolution's mesh ground, `post_step_below`).
    fn post_step_truck_physics(&mut self, i: usize) {
        let dt = self.world.step;
        let lost = self.lost_wheels_of(i);
        let w = &self.world;
        let t = &mut self.trucks[i];
        let reference = heli_reference(t);
        let heli;
        let base: &dyn Mtm2Ground = match (t.on_heli_ground, w.ground.evo_mesh()) {
            (true, _) if w.has_heli_ground() => {
                heli = HeliGround { world: w, reference, carried: t.state.pos[1] };
                &heli
            }
            // On 4x4 Evolution's mesh ground the post-step reads the meshes probe by probe (`post_step_below`), the ground
            // that hides a lost wheel laid over each reading.
            (_, Some(mesh)) => {
                post_step_below(&mut t.state, &t.params, mesh, dt, lost.as_ref());
                return;
            }
            _ => &w.ground,
        };
        // Hockey's rink ground (`extensionSessionGround`).
        let rink;
        let base: &dyn Mtm2Ground = if w.rink_ground {
            rink = crate::extensions::hockey::RinkGround { base, meshes: w.ground.surface_boxes() };
            &rink
        } else {
            base
        };
        // The ground that hides a lost wheel, at the pose the post-step starts from (combat_ground.rs).
        let lost_ground;
        let ground: &dyn Mtm2Ground = match &lost {
            Some(l) => {
                let mut m = [0.0; 9];
                euler_to_matrix(t.state.euler[0], t.state.euler[1], t.state.euler[2], &mut m);
                lost_ground = crate::extensions::combat_ground::LostWheelGround::new(base, &t.state.pos, &m, &t.params, l);
                &lost_ground
            }
            None => base,
        };
        post_step_truck(&mut t.state, &t.params, ground, dt);
    }

    /// The wheels truck `i` has lost, its own ground hiding them (`groundFor`: the mode's, else Loose Wheels'); none
    /// when every wheel is on.
    fn lost_wheels_of(&self, i: usize) -> Option<[bool; 4]> {
        let of = |r: &Option<Box<dyn crate::extensions::ExtensionRuntime>>| r.as_ref().and_then(|e| e.lost_wheels(self, i));
        of(&self.extension).or_else(|| of(&self.mutator)).filter(|l| l.iter().any(|x| *x))
    }
}

/// The ground limit reads (`normal`, `height`, `surface`) each of the post-step's probes makes: its push-out probes
/// (16 contact points) come first, then its four wheels.
const PROBE_READS: usize = 3;
const PUSH_OUT_PROBES: usize = 16;

/// 4x4 Evolution's mesh ground for one post-step: each query at the limit its probe has (the probes counted in
/// the order the post-step makes them), and, with `check`, whether the answer at a second limit would differ.
struct ScheduledMesh<'a> {
    mesh: &'a RoadGround<TerrainGround>,
    reads: std::cell::Cell<usize>,
    limit_of: &'a dyn Fn(usize) -> f64,
    check_of: Option<&'a dyn Fn(usize) -> Option<f64>>,
    differs: std::cell::Cell<bool>,
}

impl ScheduledMesh<'_> {
    fn new<'a>(mesh: &'a RoadGround<TerrainGround>, limit_of: &'a dyn Fn(usize) -> f64, check_of: Option<&'a dyn Fn(usize) -> Option<f64>>) -> ScheduledMesh<'a> {
        ScheduledMesh { mesh, reads: std::cell::Cell::new(0), limit_of, check_of, differs: std::cell::Cell::new(false) }
    }
    /// This read's limit, after noting whether the answers at it and at the check's limit differ.
    fn limit(&self, x: f64, y: f64, z: f64) -> f64 {
        let k = self.reads.get();
        self.reads.set(k + 1);
        let limit = (self.limit_of)(k);
        if let Some(other) = self.check_of.and_then(|c| c(k)) {
            if other != limit && self.answers(x, y, z, limit) != self.answers(x, y, z, other) {
                self.differs.set(true);
            }
        }
        limit
    }
    /// Everything the mesh ground says of a point under `limit`, as bits.
    fn answers(&self, x: f64, y: f64, z: f64, limit: f64) -> (u64, [u64; 3], i32) {
        let f = || limit;
        let v = self.mesh.below(&f);
        let mut n = [0.0, 1.0, 0.0];
        v.normal(x, z, &mut n);
        (v.height(x, z).to_bits(), n.map(f64::to_bits), v.surface(x, y, z))
    }
}

impl Mtm2Ground for ScheduledMesh<'_> {
    fn height(&self, x: f64, z: f64) -> f64 {
        let limit = self.limit(x, 0.0, z);
        let f = || limit;
        self.mesh.below(&f).height(x, z)
    }
    fn normal(&self, x: f64, z: f64, out: &mut [f64; 3]) {
        let limit = self.limit(x, 0.0, z);
        let f = || limit;
        self.mesh.below(&f).normal(x, z, out)
    }
    fn surface(&self, x: f64, y: f64, z: f64) -> i32 {
        let limit = self.limit(x, y, z);
        let f = || limit;
        self.mesh.below(&f).surface(x, y, z)
    }
    fn water_level_ft(&self) -> Option<f64> {
        self.mesh.base.water_level_ft()
    }
    fn weather(&self) -> i32 {
        self.mesh.base.weather()
    }
    fn ramps(&self) -> &[SimRamp] {
        self.mesh.base.ramps()
    }
    fn rules(&self) -> Option<&Mtm2Rules> {
        self.mesh.rules.as_ref().or(self.mesh.base.rules())
    }
}

/// How far under a truck's origin 4x4 Evolution's meshes still count as its ground: the JS's foot
/// (`meshGround.below(() => state.pos[1] - 1)`), but no deeper than the truck's lowest wheel centre. A vehicle whose
/// wheels sit high on its body (a 4x4 Evolution 1 rally car's hubs are 0.5 ft over its origin) rests with its origin
/// under a foot over the deck, so under the JS's rule the deck it stands on stops counting and it falls through the
/// bridge (OMC, user 2026-12-07; docs/OPENMTM2_BUGS.md). A surface at or under the wheel centres is one the tires
/// can be standing on; a truck with its hubs a foot or more under its origin keeps the JS's foot.
fn mesh_limit_drop(hubs: &[[f64; 3]; 4]) -> f64 {
    let lowest = hubs.iter().map(|h| h[1]).fold(f64::INFINITY, f64::min);
    if lowest.is_finite() {
        (-lowest).min(1.0)
    } else {
        1.0
    }
}

/// The post-step on 4x4 Evolution's mesh ground, where a truck's ground is the meshes at or below a foot under its
/// origin, read at every query (`meshGround.below(() => state.pos[1] - 1)`): the JS's push-out moves the truck between
/// its probes, so each probe reads the height the pushes before it left. Rust cannot read the state the post-step is
/// changing, so the post-step is run on the height each probe has, found as follows (OpenPhotex's own `post_step_truck`
/// throughout; only the limits are this port's):
///   - with the start's height for every probe: no push moved the truck, and that is the JS's post-step;
///   - else again, the wheels at the height the push-out ended at, checking that every push-out probe answers the
///     same at the end's height as at the start's: the pushes only lift the truck (every normal they go along points
///     up), so then they answer the same at every height between, which is the JS's post-step;
///   - else (a probe met a deck edge between the two, or a normal pointed down) each probe's height is found in turn,
///     the post-step run with the probes after it held off the ground.
fn post_step_below(s: &mut Mtm2TruckState, p: &Mtm2TruckParams, mesh: &RoadGround<TerrainGround>, dt: f64, lost: Option<&[bool; 4]>) {
    // A truck that has lost wheels: the ground that hides them over the meshes (combat_ground.rs), which asks the
    // meshes once a query, as they count.
    let post = |s: &mut Mtm2TruckState, view: &ScheduledMesh| match lost {
        Some(l) => {
            let mut m = [0.0; 9];
            euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut m);
            let g = crate::extensions::combat_ground::LostWheelGround::new(view, &s.pos, &m, p, l);
            post_step_truck(s, p, &g, dt);
        }
        None => post_step_truck(s, p, view, dt),
    };
    let start = s.clone();
    let y0 = start.pos[1];
    let drop = mesh_limit_drop(&p.hubs);
    let lo = y0 - drop;
    let constant = |_: usize| lo;
    post(s, &ScheduledMesh::new(mesh, &constant, None));
    let y_end = s.pos[1];
    if y_end == y0 || start.heli_timer > 0.0 {
        return;
    }
    let hi = y_end - drop;
    let push_out = PUSH_OUT_PROBES * PROBE_READS;
    let wheels_at_end = |k: usize| if k < push_out { lo } else { hi };
    let check = |k: usize| if k < push_out { Some(hi) } else { None };
    let mut again = start.clone();
    let view = ScheduledMesh::new(mesh, &wheels_at_end, Some(&check));
    post(&mut again, &view);
    let lifts_only = (0..PUSH_OUT_PROBES).all(|j| start.normals[j * 3 + 1] >= 0.0);
    if lifts_only && !view.differs.get() && again.pos[1] == y_end {
        *s = again;
        return;
    }
    // Each push-out probe's height in turn: the post-step with every later probe off the ground (its contact point a
    // million feet up, its depth none) moves the truck only by the pushes up to it.
    let mut ys = [y0; PUSH_OUT_PROBES + 1];
    for j in 0..PUSH_OUT_PROBES {
        let mut cut = start.clone();
        for k in j + 1..PUSH_OUT_PROBES {
            cut.contact_points[k * 3..k * 3 + 3].copy_from_slice(&[0.0, 1e6, 0.0]);
            cut.depths[k] = -9999.0;
        }
        let known = ys;
        let schedule = |r: usize| known[(r / PROBE_READS).min(PUSH_OUT_PROBES)] - 1.0;
        post(&mut cut, &ScheduledMesh::new(mesh, &schedule, None));
        ys[j + 1] = cut.pos[1];
    }
    let schedule = |r: usize| ys[(r / PROBE_READS).min(PUSH_OUT_PROBES)] - 1.0;
    *s = start;
    post(s, &ScheduledMesh::new(mesh, &schedule, None));
}

/// The JS draws a computer driver's drag reaction as 0 to 0.15 s over its base from `Math.random`; this port takes
/// the middle of that spread, so a drag replays the same.
pub const DRAG_REACTION_SPREAD_S: f64 = 0.075;

/// The course height the helicopter carries a truck to on meshes (`heliGround`'s reference): its segment's start, or
/// the straight before an arc, else the truck's own height.
fn heli_reference(t: &Truck) -> f64 {
    match (&t.recovery.segment, &t.recovery.previous) {
        (None, _) => t.state.pos[1],
        (Some(CourseSegment::Straight(s)), _) => s.start[1],
        (Some(CourseSegment::Arc(_)), Some(CourseSegment::Straight(p))) => p.end[1],
        _ => t.state.pos[1],
    }
}

// ---- The frame's box list (MTM2_PHYSICS.md 14.15) ----

impl Session {
    /// Whether thing (x, z, radius) is within `r` + its radius + 10 ft of a box at (bx, bz) on x and z, the short
    /// way round the world's seam (`nearListing`).
    fn near_listing(&self, x: f64, z: f64, r: f64, bx: f64, bz: f64, b_radius: f64) -> bool {
        let range = r + b_radius + 10.0;
        self.world.wrap_delta(bx - x).abs() < range && self.world.wrap_delta(bz - z).abs() < range
    }

    /// Whether truck `i` brings level box `k` into the frame's list (`bringsIn`).
    fn brings_in(&self, k: usize, i: usize) -> bool {
        let (b, t, w) = (&self.level_boxes[k], &self.trucks[i], &self.world);
        self.near_listing(t.state.pos[0], t.state.pos[2], t.radius, b.pos[0], b.pos[2], b.radius)
            && ((i == 0 && !t.autopilot) || !w.mtm2_listing || w.solid_for_all || listed_by_computer_truck(b.box_type, self.box_meta[k].has_model, w.network_drivers))
    }

    /// This frame's boxes: those within r + R + 10 ft on x and z of a truck or of a box already listed, and those
    /// moving faster than 0.1 ft/s; then the ramps (14.19) (`listBoxes`).
    fn list_boxes(&mut self) {
        if self.world.chain_fast {
            self.list_chain();
            return;
        }
        self.listed.clear();
        for cell in self.list_grid.iter_mut() {
            cell.clear();
        }
        let lc = self.world.list_cells;
        for k in 0..self.level_boxes.len() {
            if self.box_meta[k].ghost {
                continue;
            }
            let b = &self.level_boxes[k];
            let moving = hypot3(b.vel[0], b.vel[1], b.vel[2]) > 0.1;
            let listed = moving || (0..self.trucks.len()).any(|i| self.brings_in(k, i)) || self.listed_near(b.pos[0], b.pos[2], b.radius);
            if listed {
                self.listed.push(k);
                let (x, z, r) = (b.pos[0], b.pos[2], b.radius);
                let grid = &mut self.list_grid;
                lc.each(x, z, r + 10.0, |cell| {
                    grid[cell].push(k);
                    false
                });
            }
        }
        // An extension's own loose objects (Combat's lost wheels) and Loose Wheels' are always in the list, after the
        // level's (`self.loose`): every truck meets them, and a ramp near one is listed.
        let mut ramps = std::mem::take(&mut self.world.ground.terrain_ground_mut().ramps);
        ramps.clear();
        for r in &self.world.all_ramps {
            let near_truck = self.trucks.iter().any(|t| self.near_listing(t.state.pos[0], t.state.pos[2], t.radius, r.pos[0], r.pos[2], r.radius));
            let near_loose = || self.loose.iter().any(|b| self.near_listing(b.sim.pos[0], b.sim.pos[2], b.sim.radius, r.pos[0], r.pos[2], r.radius));
            if near_truck || self.listed_near(r.pos[0], r.pos[2], r.radius) || near_loose() {
                ramps.push(r.clone());
            }
        }
        self.world.ground.terrain_ground_mut().ramps = ramps;
    }

    /// "Near a box already listed", through the grid of the boxes listed so far (`listedNear`).
    fn listed_near(&self, x: f64, z: f64, radius: f64) -> bool {
        let mut hit = false;
        self.world.list_cells.each(x, z, radius, |cell| {
            for &o in &self.list_grid[cell] {
                let ob = &self.level_boxes[o];
                if self.near_listing(ob.pos[0], ob.pos[2], ob.radius, x, z, radius) {
                    hit = true;
                    return true;
                }
            }
            false
        });
        hit
    }

    /// The boxes of `cells` whose squares may meet the square of half side `reach` about (x, z), each once,
    /// gathered first (`stillAround`).
    fn still_around(chain: &mut Chain, lc: ListCells, x: f64, z: f64, reach: f64, live: bool) -> Vec<usize> {
        chain.around_query = chain.around_query.wrapping_add(1);
        let query = chain.around_query;
        let mut found = Vec::new();
        let (cells, boxes) = if live { (&chain.live_cells, &mut chain.boxes) } else { (&chain.still_cells, &mut chain.boxes) };
        lc.each(x, z, reach, |cell| {
            for &b in &cells[cell] {
                if boxes[b].seen_at != query {
                    boxes[b].seen_at = query;
                    found.push(b);
                }
            }
            false
        });
        found
    }

    /// listBoxes's "near a listed box" for `o` before `b`, where both stood when the list was made (`listedNearAt`).
    fn listed_near_at(&self, o: usize, b: usize) -> bool {
        let (ob, bb) = (&self.level_boxes[o], &self.level_boxes[b]);
        let (oc, bc) = (&self.chain.boxes[o], &self.chain.boxes[b]);
        let range = ob.radius + bb.radius + 10.0;
        self.world.wrap_delta(bc.list_x - oc.list_x).abs() < range && self.world.wrap_delta(bc.list_z - oc.list_z).abs() < range
    }

    fn add_to_cells(lc: ListCells, cells: &mut [Vec<usize>], b: &SimBox, k: usize) {
        lc.each(b.pos[0], b.pos[2], 2.0 * b.radius + 10.0, |cell| {
            cells[cell].push(k);
            false
        });
    }

    fn prepare_chain(&mut self) {
        let lc = self.world.list_cells;
        let n = self.level_boxes.len();
        self.chain.still_cells = vec![Vec::new(); lc.count()];
        self.chain.live_cells = vec![Vec::new(); lc.count()];
        self.chain.live.clear();
        self.chain.boxes = self.level_boxes.iter().map(|b| ChainBox { list_x: b.pos[0], list_z: b.pos[2], ..ChainBox::default() }).collect();
        for k in 0..n {
            if self.box_meta[k].ghost {
                continue;
            }
            if !self.box_meta[k].inert {
                self.chain.live.push(k);
                continue;
            }
            let b = &self.level_boxes[k];
            Session::add_to_cells(lc, &mut self.chain.still_cells, b, k);
            // An inert box's speed never changes: one set moving (over 0.1 ft/s) is a seed every step.
            if hypot3(b.vel[0], b.vel[1], b.vel[2]) > 0.1 {
                self.chain.still_moving.push(k);
            }
        }
        for k in 0..n {
            if self.box_meta[k].ghost || !self.box_meta[k].inert {
                continue;
            }
            let b = &self.level_boxes[k];
            let found = Session::still_around(&mut self.chain, lc, b.pos[0], b.pos[2], b.radius, false);
            let before: Vec<usize> = found.into_iter().filter(|&o| o < k && self.listed_near_at(o, k)).collect();
            self.chain.boxes[k].chain_before = Some(before);
        }
        self.chain.prepared = true;
    }

    /// Whether listBoxes lists level box `k` this step (`isListed`).
    fn is_listed(&mut self, k: usize) -> bool {
        let step = self.chain.list_step;
        if self.chain.boxes[k].memo_at == step {
            return self.chain.boxes[k].memo_listed;
        }
        let lc = self.world.list_cells;
        let mut stack = vec![k];
        while let Some(&b) = stack.last() {
            if self.chain.boxes[b].memo_at == step {
                stack.pop();
                continue;
            }
            let mut listed_now = self.chain.boxes[b].seed_at == step;
            let mut waiting: Option<usize> = None;
            if !listed_now {
                // `eachBefore`: the inert boxes it keeps (or, without, the still grid), then the live ones.
                let visit = |this: &Session, o: usize, waiting: &mut Option<usize>, listed_now: &mut bool| -> bool {
                    let chain = &this.chain;
                    if waiting.is_some() || *listed_now || !this.listed_near_at(o, b) {
                        return *listed_now;
                    }
                    if chain.boxes[o].memo_at != step {
                        *waiting = Some(o);
                    } else if chain.boxes[o].memo_listed {
                        *listed_now = true;
                    }
                    *listed_now
                };
                let (bx, bz, br) = (self.chain.boxes[b].list_x, self.chain.boxes[b].list_z, self.level_boxes[b].radius);
                let mut stopped = false;
                if let Some(before) = self.chain.boxes[b].chain_before.clone() {
                    for o in before {
                        if visit(self, o, &mut waiting, &mut listed_now) {
                            stopped = true;
                            break;
                        }
                    }
                } else {
                    let found = Session::still_around(&mut self.chain, lc, bx, bz, br, false);
                    for o in found {
                        if o < b {
                            visit(self, o, &mut waiting, &mut listed_now);
                        }
                    }
                }
                if !stopped {
                    let found = Session::still_around(&mut self.chain, lc, bx, bz, br, true);
                    for o in found {
                        if o < b {
                            visit(self, o, &mut waiting, &mut listed_now);
                        }
                    }
                }
            }
            if let (Some(wt), false) = (waiting, listed_now) {
                stack.push(wt);
                continue;
            }
            let cb = &mut self.chain.boxes[b];
            cb.memo_at = step;
            cb.memo_listed = listed_now;
            stack.pop();
        }
        self.chain.boxes[k].memo_listed
    }

    /// The list without going through it (`listChain`): which boxes listBoxes would list, asked only of the boxes that
    /// matter this step.
    fn list_chain(&mut self) {
        if !self.chain.prepared {
            self.prepare_chain();
        }
        let lc = self.world.list_cells;
        self.chain.list_step = self.chain.list_step.wrapping_add(1);
        let step = self.chain.list_step;
        // The live boxes stand where they are this step.
        for cell in self.chain.live_cells.iter_mut() {
            cell.clear();
        }
        let live = std::mem::take(&mut self.chain.live);
        for &k in &live {
            let b = &self.level_boxes[k];
            self.chain.boxes[k].list_x = b.pos[0];
            self.chain.boxes[k].list_z = b.pos[2];
            Session::add_to_cells(lc, &mut self.chain.live_cells, b, k);
        }
        // The seeds: what moves faster than 0.1 ft/s, and what a truck brings in. With none, nothing is listed.
        self.chain.list_any = false;
        for &k in &live {
            let v = self.level_boxes[k].vel;
            if hypot3(v[0], v[1], v[2]) > 0.1 {
                self.chain.boxes[k].seed_at = step;
                self.chain.list_any = true;
            }
        }
        for j in 0..self.chain.still_moving.len() {
            let k = self.chain.still_moving[j];
            self.chain.boxes[k].seed_at = step;
            self.chain.list_any = true;
        }
        for i in 0..self.trucks.len() {
            let (x, z, r) = (self.trucks[i].state.pos[0], self.trucks[i].state.pos[2], self.trucks[i].radius);
            for live_cells in [false, true] {
                let found = Session::still_around(&mut self.chain, lc, x, z, r, live_cells);
                for k in found {
                    if self.chain.boxes[k].seed_at != step && self.brings_in(k, i) {
                        self.chain.boxes[k].seed_at = step;
                        self.chain.list_any = true;
                    }
                }
            }
        }
        let mut listed_live = std::mem::take(&mut self.chain.listed_live);
        listed_live.clear();
        for &k in &live {
            if self.is_listed(k) {
                listed_live.push(k);
            }
        }
        self.chain.live = live;
        self.chain.listed_live = listed_live;
        // An extension's own and Loose Wheels' boxes (`extraBoxes`): with any, the list has something.
        if !self.loose.is_empty() {
            self.chain.list_any = true;
        }
        let mut ramps = std::mem::take(&mut self.world.ground.terrain_ground_mut().ramps);
        ramps.clear();
        for ri in 0..self.world.all_ramps.len() {
            let r = &self.world.all_ramps[ri];
            let (rx, rz, rr) = (r.pos[0], r.pos[2], r.radius);
            let mut near = self.trucks.iter().any(|t| self.near_listing(t.state.pos[0], t.state.pos[2], t.radius, rx, rz, rr))
                || self.chain.listed_live.iter().any(|&o| {
                    let ob = &self.level_boxes[o];
                    self.near_listing(ob.pos[0], ob.pos[2], ob.radius, rx, rz, rr)
                })
                || self.loose.iter().any(|b| self.near_listing(b.sim.pos[0], b.sim.pos[2], b.sim.radius, rx, rz, rr));
            if !near {
                let found = Session::still_around(&mut self.chain, lc, rx, rz, rr, false);
                for o in found {
                    let ob = &self.level_boxes[o];
                    if !near && self.near_listing(ob.pos[0], ob.pos[2], ob.radius, rx, rz, rr) && self.is_listed(o) {
                        near = true;
                    }
                }
            }
            if near {
                ramps.push(self.world.all_ramps[ri].clone());
            }
        }
        self.world.ground.terrain_ground_mut().ramps = ramps;
    }

    /// The listed boxes within `reach` + their radius of (x, z) on x and z, in the list's order, that pass `test`
    /// (`listedAround`), into `out`.
    fn listed_around(&mut self, x: f64, z: f64, reach: f64, test: impl Fn(&SimBox) -> bool, out: &mut Vec<usize>) {
        out.clear();
        if !self.world.chain_fast {
            out.extend(self.listed.iter().copied().filter(|&k| test(&self.level_boxes[k])));
            return;
        }
        let lc = self.world.list_cells;
        let found = Session::still_around(&mut self.chain, lc, x, z, reach, false);
        for k in found {
            if test(&self.level_boxes[k]) && self.is_listed(k) {
                out.push(k);
            }
        }
        for &k in &self.chain.listed_live {
            if test(&self.level_boxes[k]) {
                out.push(k);
            }
        }
        out.sort_unstable();
    }
}

// ---- The pair tests (14.14, 14.17, 14.19, 14.20, 14.21) ----

/// Two different elements of a slice, both mutable.
fn two_mut<T>(v: &mut [T], a: usize, b: usize) -> (&mut T, &mut T) {
    assert!(a != b, "a pair of one");
    if a < b {
        let (x, y) = v.split_at_mut(b);
        (&mut x[a], &mut y[0])
    } else {
        let (x, y) = v.split_at_mut(a);
        (&mut y[0], &mut x[b])
    }
}

impl Session {
    fn pair_tests(&mut self) {
        let dt = self.world.step;
        let world_ft = self.world.world_ft;
        self.pair_step += 1;
        let n = self.trucks.len();
        let cp4_net = self.remote_policy == RemotePolicy::Cp4;
        for i in 0..n {
            for j in i + 1..n {
                let (a, b) = two_mut(&mut self.trucks, i, j);
                let f0 = a.state.ext_force;
                // A CP4 room: one of this machine's trucks against a remote copy is a hit to report (0x27, 18.3).
                let mixed = cp4_net && a.remote != b.remote;
                let copy_is_a = mixed && a.remote;
                let copy_before = if mixed {
                    let c = if copy_is_a { &a.state } else { &b.state };
                    Some((c.ext_force, c.ext_moment))
                } else {
                    None
                };
                // How fast they close on each other, along the line between them, before the pair's response.
                let closing = closing_speed_of(&a.state, &b.state);
                let met = collide_trucks(TruckBody { s: &mut a.state, p: &a.params }, TruckBody { s: &mut b.state, p: &b.params }, dt, &self.world.rules, world_ft);
                if let Some((bf, bm)) = copy_before {
                    let d = hypot3(a.state.pos[0] - b.state.pos[0], a.state.pos[1] - b.state.pos[1], a.state.pos[2] - b.state.pos[2]);
                    if d < truck_radius(&a.params) + truck_radius(&b.params) {
                        let ci = if copy_is_a { i } else { j };
                        let cs = if copy_is_a { &a.state } else { &b.state };
                        let h = &mut self.hit_net[ci];
                        h.contact_at = self.wall_now;
                        if self.wall_now - h.sent_at >= cp4_sync::SEND_GAP_S {
                            for k in 0..3 {
                                h.lin[k] += (cs.ext_force[k] - bf[k]) * dt;
                                h.ang[k] += (cs.ext_moment[k] - bm[k]) * dt;
                            }
                            h.source = Some(if copy_is_a { j } else { i });
                        }
                    }
                }
                // A hull against a hull: the pair's forces changed. Remember the hardest hit and where the trucks met.
                let f = a.state.ext_force;
                let force = hypot3(f[0] - f0[0], f[1] - f0[1], f[2] - f0[2]);
                if force > 0.0 {
                    let (la, lb) = (a.lane, b.lane);
                    let key = i * 4096 + j;
                    let last = self.pair_met.insert(key, self.pair_step);
                    // Their crash (0x429cb0): from the player's truck when it is one of them, else the second's.
                    let fresh = last.map_or(true, |l| (self.pair_step - l) as f64 * dt >= CRASH_APART_S);
                    if fresh && closing >= CRASH_MIN_FT_S {
                        let from = if i == 0 { &mut *a } else { &mut *b };
                        from.snd.crash = max(from.snd.crash, closing);
                    }
                    let mut where_ = [0.0; 3];
                    for k in 0..3 {
                        where_[k] = (a.state.pos[k] + b.state.pos[k]) / 2.0;
                    }
                    if self.contact_record {
                        let key = i * 4096 + j;
                        let now = self.time;
                        let step = self.pair_step;
                        let entry = self.contact_active.entry(key).or_insert(ActiveTruckContact {
                            start_time: now,
                            last_time: now,
                            last_step: step,
                            steps: 0,
                            peak_closing_ft_s: closing,
                            peak_force: 0.0,
                            impulse: 0.0,
                            hull: false,
                            wheels: false,
                            pos: where_,
                        });
                        entry.last_time = now;
                        entry.last_step = step;
                        entry.steps = entry.steps.saturating_add(1);
                        if closing > entry.peak_closing_ft_s { entry.peak_closing_ft_s = closing; }
                        if force > entry.peak_force {
                            entry.peak_force = force;
                            entry.pos = where_;
                        }
                        entry.impulse += force * dt;
                        entry.hull |= met.hull;
                        entry.wheels |= met.wheels;
                    }
                    // `hull`: bodywork met, not only tires (which throw no sparks).
                    for t in [&mut *a, &mut *b] {
                        let hull = met.hull || t.touch.is_some_and(|x| x.hull);
                        t.snd.collide = max(t.snd.collide, force);
                        match t.touch.as_mut() {
                            Some(x) if !(force > x.force) => {
                                x.steps += 1;
                                x.hull = hull;
                            }
                            _ => {
                                let steps = t.touch.map_or(0, |x| x.steps) + 1;
                                t.touch = Some(Touch { force, pos: where_, steps, hull });
                            }
                        }
                    }
                    if let Some(d) = self.drag.as_mut() {
                        drag_collision(d, la, lb);
                    }
                    // An extension's `touch`, told once the pairs are done (the JS tells it here; the pair holds the
                    // trucks borrowed, and Race & Rumble's only notes the racer's speed, after this step's later pairs).
                    // Loose Wheels' `touch` too, after the mode's.
                    if self.extension.is_some() || self.mutator.is_some() {
                        self.ext_touches.push((i, j));
                    }
                }
            }
        }
        if !self.ext_touches.is_empty() {
            let touches = std::mem::take(&mut self.ext_touches);
            for &(a, b) in &touches {
                self.with_extension(|e, s| e.touch(s, a, b));
                self.with_mutator(|m, s| m.touch(s, a, b));
            }
            self.ext_touches = touches;
            self.ext_touches.clear();
        }
        let rules_owned = self.world.rules.clone();
        let mut grounds = std::mem::take(&mut self.scratch_grounds);
        grounds.clear();
        let mut listed = Vec::new();
        for ti in 0..n {
            self.trucks[ti].near.clear();
            if self.trucks[ti].state.heli_timer > 0.0 {
                continue;
            }
            {
                let w = &self.world;
                let t = &mut self.trucks[ti];
                let (x, z) = (t.state.pos[0], t.state.pos[2]);
                t.ground_boxes.clear();
                if let Some((ra0, ra1)) = &w.ra {
                    ground_boxes_around(ra0, ra1, x, z, &mut t.ground_boxes, w.ground_box_step_ft, w.world_cells, w.ground_box_base_ft)
                        .expect("at most nine ground boxes");
                    for k in 0..t.ground_boxes.len() {
                        t.near.push(Near::Ground(k));
                    }
                }
                self.scratch_walls.clear();
                w.walls_around(x, z, t.radius, &mut self.scratch_walls);
                t.near.extend(self.scratch_walls.iter().map(|&k| Near::Wall(k)));
            }
            // Each test is made with the truck as the copy nearest the thing it is tested against.
            let rules = Some(&rules_owned);
            {
                let w = &mut self.world;
                let t = &mut self.trucks[ti];
                for k in 0..t.near.len() {
                    match t.near[k] {
                        Near::Ground(g) => {
                            let b = &mut t.ground_boxes[g];
                            with_nearest(&mut t.state, b.pos[0], b.pos[2], world_ft, |s| collide_truck_immovable_box(s, &t.params, b, dt, rules));
                        }
                        Near::Wall(wk) => {
                            // A 4x4 Evolution tree is leaned when touched, not solid (`knockTree`).
                            if let Some(id) = &w.wall_tree[wk] {
                                let b = &w.walls[wk];
                                let (fallen, footprint, params) = (&mut self.fallen, &mut t.footprint, &t.params);
                                with_nearest(&mut t.state, b.pos[0], b.pos[2], world_ft, |s| Session::knock_tree(fallen, footprint, params, s, b, id));
                                continue;
                            }
                            let b = &mut w.walls[wk];
                            with_nearest(&mut t.state, b.pos[0], b.pos[2], world_ft, |s| collide_truck_immovable_box(s, &t.params, b, dt, rules));
                        }
                    }
                }
            }
            {
                let w = &self.world;
                let t = &mut self.trucks[ti];
                self.scratch_seen.clear();
                w.faces_around(t.state.pos[0], t.state.pos[2], t.radius, &mut self.scratch_seen);
                for &fk in &self.scratch_seen {
                    let f = &w.faces[fk];
                    with_nearest(&mut t.state, f.centre[0], f.centre[2], world_ft, |s| collide_truck_face(s, &t.params, f, dt));
                }
            }
            // A box further off on x or z than the pair's widest sphere is separated by collideTruckBox's first test,
            // which returns at once with nothing changed: not called.
            let (tx, tz, big_r) = (self.trucks[ti].state.pos[0], self.trucks[ti].state.pos[2], truck_radius(&self.trucks[ti].params));
            let special = self.extension.as_ref().and_then(|e| e.special_box());
            let wf = self.world.world_ft;
            let close = move |b: &SimBox| {
                let reach = 2.0 * (big_r + b.radius);
                wrap_delta(b.pos[0] - tx, wf).abs() < reach && wrap_delta(b.pos[2] - tz, wf).abs() < reach
            };
            if self.world.chain_fast {
                self.listed_around(tx, tz, 2.0 * big_r, close, &mut listed);
            } else {
                listed.clear();
                // The mode's special box (Hockey's puck) is tested whatever its distance.
                listed.extend(self.listed.iter().copied().filter(|&k| Some(k) == special || close(&self.level_boxes[k])));
            }
            let mut moved_special = false;
            for &k in &listed {
                let t = &mut self.trucks[ti];
                let b = &mut self.level_boxes[k];
                let force = b.force;
                let touch = with_nearest(&mut t.state, b.pos[0], b.pos[2], world_ft, |s| collide_truck_box(s, &t.params, b, dt, Some(&rules_owned)));
                // `collideSpecial`: the truck moved the special box when the collision changed its force.
                if Some(k) == special && b.force != force {
                    moved_special = true;
                }
                if let (Some(touch), Some(sit)) = (touch, self.box_meta[k].sit_index) {
                    // A truck touched a level object: its sound, the hardest contact of the reply.
                    if t.snd.hit.map_or(true, |h| touch.speed > h.force) {
                        let s = &t.state;
                        t.snd.hit = Some(ObjectHit {
                            sit_index: sit,
                            force: touch.speed,
                            offset: [wrap_delta(b.pos[0] - s.pos[0], world_ft), b.pos[1] - s.pos[1], wrap_delta(b.pos[2] - s.pos[2], world_ft)],
                        });
                    }
                }
            }
            if moved_special {
                self.with_extension(|e, _| e.special_touched(ti));
            }
            // The runtimes' loose boxes, after the level's (the list ends with them); they have no SIT index, so no sound.
            for b in self.loose.iter_mut() {
                if !close(&b.sim) {
                    continue;
                }
                let t = &mut self.trucks[ti];
                let sim = &mut b.sim;
                with_nearest(&mut t.state, sim.pos[0], sim.pos[2], world_ft, |s| collide_truck_box(s, &t.params, sim, dt, Some(&rules_owned)));
            }
            if !self.crush_cars.is_empty() {
                let g = &self.world.ground;
                let normal = |x: f64, z: f64| {
                    let mut o = [0.0; 3];
                    g.normal(x, z, &mut o);
                    o
                };
                let mut ctx = TopCrushContext { edge: EdgeContext { ground_normal: &normal, dt }, edges: self.crush_edges };
                let t = &mut self.trucks[ti];
                for car in self.crush_cars.iter_mut() {
                    let (cx, cz) = (car.pos[0], car.pos[2]);
                    with_nearest(&mut t.state, cx, cz, world_ft, |s| collide_truck_top_crush(car, s, &t.params, &mut ctx));
                }
                self.crush_edges = ctx.edges;
            }
            // Ramp sides and front ends are walls (14.19), for ramps within reach of the truck.
            {
                let w = &self.world;
                let t = &mut self.trucks[ti];
                for r in w.ground.ramps() {
                    let d = hypot3(w.wrap_delta(r.pos[0] - t.state.pos[0]), r.pos[1] - t.state.pos[1], w.wrap_delta(r.pos[2] - t.state.pos[2]));
                    if d < r.radius + t.radius {
                        with_nearest(&mut t.state, r.pos[0], r.pos[2], world_ft, |s| collide_truck_ramp(r, s, &t.params, None));
                    }
                }
            }
            let t = &self.trucks[ti];
            grounds.extend(t.near.iter().map(|&x| (ti, x)));
        }
        // Two boxes that never move never meet: each pair has a moving one first. Through a grid
        // (worker/box-pairs.js): only the pairs that can meet, in the full loops' order.
        self.box_pairs_step(&grounds);
        self.scratch_grounds = grounds;
        if self.contact_record && !self.contact_active.is_empty() {
            let gap_steps = (CRASH_APART_S / dt).ceil().max(1.0) as u64;
            let step_now = self.pair_step;
            let active = &mut self.contact_active;
            let events = &mut self.contact_events;
            active.retain(|&key, ep| {
                if step_now.saturating_sub(ep.last_step) > gap_steps {
                    events.push(TruckContactEvent {
                        a: key / 4096,
                        b: key % 4096,
                        start_time: ep.start_time,
                        end_time: ep.last_time,
                        steps: ep.steps,
                        peak_closing_ft_s: ep.peak_closing_ft_s,
                        peak_force: ep.peak_force,
                        impulse: ep.impulse,
                        hull: ep.hull,
                        wheels: ep.wheels,
                        pos: ep.pos,
                    });
                    false
                } else {
                    true
                }
            });
        }
    }

    fn box_pairs_step(&mut self, grounds: &[(usize, Near)]) {
        let dt = self.world.step;
        let pos_r = |s: &Session, b: PairRef| -> ([f64; 3], f64, bool) {
            let sb = match b {
                PairRef::Level(k) => &s.level_boxes[k],
                PairRef::Loose(k) => &s.loose[k].sim,
                PairRef::Other(ti, Near::Ground(g)) => &s.trucks[ti].ground_boxes[g],
                PairRef::Other(_, Near::Wall(w)) => &s.world.walls[w],
                PairRef::Special(j) => &s.extension.as_ref().expect("a mode with special walls").special_walls()[j],
            };
            (sb.pos, sb.radius, sb.dynamic)
        };
        let mut moving: Vec<PairRef> = Vec::new();
        let mut still: Vec<PairRef> = Vec::new();
        if self.world.chain_fast {
            // The list's still boxes that matter are those within a mover's reach.
            let with_grounds: &[(usize, Near)] = if self.chain.list_any { grounds } else { &[] };
            for &k in &self.chain.listed_live {
                if self.level_boxes[k].dynamic {
                    moving.push(PairRef::Level(k));
                }
            }
            for k in 0..self.loose.len() {
                if self.loose[k].sim.dynamic {
                    moving.push(PairRef::Loose(k));
                }
            }
            for &(ti, x) in with_grounds {
                if pos_r(self, PairRef::Other(ti, x)).2 {
                    moving.push(PairRef::Other(ti, x));
                }
            }
            if moving.is_empty() {
                return;
            }
            let lc = self.world.list_cells;
            let mut near: Vec<usize> = Vec::new();
            for m in moving.clone() {
                let (p, r, _) = pos_r(self, m);
                let found = Session::still_around(&mut self.chain, lc, p[0], p[2], r, false);
                for o in found {
                    if self.is_listed(o) && !near.contains(&o) {
                        near.push(o);
                    }
                }
            }
            let mut level: Vec<usize> = near;
            level.extend(self.chain.listed_live.iter().copied().filter(|&k| !self.level_boxes[k].dynamic));
            level.sort_unstable();
            still.extend(level.into_iter().map(PairRef::Level));
            still.extend((0..self.loose.len()).filter(|&k| !self.loose[k].sim.dynamic).map(PairRef::Loose));
            for &(ti, x) in with_grounds {
                if !pos_r(self, PairRef::Other(ti, x)).2 {
                    still.push(PairRef::Other(ti, x));
                }
            }
        } else {
            // Hook: an extension's special walls (`addSpecialWalls`). The list ends with the runtimes' loose boxes.
            let mut all: Vec<PairRef> = if self.listed.is_empty() && self.loose.is_empty() {
                Vec::new()
            } else {
                self.listed
                    .iter()
                    .map(|&k| PairRef::Level(k))
                    .chain((0..self.loose.len()).map(PairRef::Loose))
                    .chain(grounds.iter().map(|&(ti, x)| PairRef::Other(ti, x)))
                    .collect()
            };
            // With the special box listed: the walls about it, once each, and the walls only it meets.
            let special = self.extension.as_ref().and_then(|e| e.special_box()).filter(|k| self.listed.contains(k));
            if let Some(k) = special {
                let b = &self.level_boxes[k];
                let mut walls = Vec::new();
                self.world.walls_around(b.pos[0], b.pos[2], b.radius, &mut walls);
                for w in walls {
                    if !all.iter().any(|x| matches!(x, PairRef::Other(_, Near::Wall(v)) if *v == w)) {
                        all.push(PairRef::Other(0, Near::Wall(w)));
                    }
                }
                let n = self.extension.as_ref().map_or(0, |e| e.special_walls().len());
                all.extend((0..n).map(PairRef::Special));
            }
            for b in all {
                if pos_r(self, b).2 {
                    moving.push(b);
                } else {
                    still.push(b);
                }
            }
        }
        if moving.is_empty() {
            return;
        }
        let pb = |s: &Session, b: PairRef| {
            let (p, r, _) = pos_r(s, b);
            PairBox { x: p[0], z: p[2], radius: r }
        };
        let mp: Vec<PairBox> = moving.iter().map(|&b| pb(self, b)).collect();
        let sp: Vec<PairBox> = still.iter().map(|&b| pb(self, b)).collect();
        let mut scratch = std::mem::take(&mut self.box_pairs);
        let rules = self.world.rules.clone();
        let mut pairs: Vec<(usize, usize, bool)> = Vec::new();
        for_each_box_pair(&mp, &sp, &mut scratch, |i, j, s| pairs.push((i, j, s)));
        self.box_pairs = scratch;
        for (i, j, is_still) in pairs {
            let a = moving[i];
            let b = if is_still { still[j] } else { moving[j] };
            self.collide_box_pair(a, b, dt, &rules);
        }
    }

    /// One pair of boxes: `collide_boxes(a, b)`, the first always a mover (a level box or a runtime's loose box).
    fn collide_box_pair(&mut self, a: PairRef, b: PairRef, dt: f64, rules: &Mtm2Rules) {
        let r = Some(rules);
        match (a, b) {
            (PairRef::Level(ka), PairRef::Level(kb)) => {
                let (x, y) = two_mut(&mut self.level_boxes, ka, kb);
                collide_boxes(x, y, dt, r);
            }
            (PairRef::Loose(ka), PairRef::Loose(kb)) => {
                let (x, y) = two_mut(&mut self.loose, ka, kb);
                collide_boxes(&mut x.sim, &mut y.sim, dt, r);
            }
            (PairRef::Level(ka), PairRef::Loose(kb)) => collide_boxes(&mut self.level_boxes[ka], &mut self.loose[kb].sim, dt, r),
            (PairRef::Loose(ka), PairRef::Level(kb)) => collide_boxes(&mut self.loose[ka].sim, &mut self.level_boxes[kb], dt, r),
            (PairRef::Level(ka), PairRef::Other(ti, Near::Ground(g))) => collide_boxes(&mut self.level_boxes[ka], &mut self.trucks[ti].ground_boxes[g], dt, r),
            (PairRef::Level(ka), PairRef::Other(_, Near::Wall(w))) => collide_boxes(&mut self.level_boxes[ka], &mut self.world.walls[w], dt, r),
            (PairRef::Loose(ka), PairRef::Other(ti, Near::Ground(g))) => collide_boxes(&mut self.loose[ka].sim, &mut self.trucks[ti].ground_boxes[g], dt, r),
            (PairRef::Loose(ka), PairRef::Other(_, Near::Wall(w))) => collide_boxes(&mut self.loose[ka].sim, &mut self.world.walls[w], dt, r),
            // A wall only the special box meets is never moved: a copy takes the pair's touch.
            (PairRef::Level(ka), PairRef::Special(j)) => {
                if let Some(mut w) = self.extension.as_ref().and_then(|e| e.special_walls().get(j).cloned()) {
                    collide_boxes(&mut self.level_boxes[ka], &mut w, dt, r);
                }
            }
            (PairRef::Loose(ka), PairRef::Special(j)) => {
                if let Some(mut w) = self.extension.as_ref().and_then(|e| e.special_walls().get(j).cloned()) {
                    collide_boxes(&mut self.loose[ka].sim, &mut w, dt, r);
                }
            }
            (PairRef::Other(..) | PairRef::Special(_), _) => {}
        }
    }
}

/// A box of the box pairs: a level box, or a truck's ground box or wall.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PairRef {
    Level(usize),
    /// A runtime's loose box (`Session::loose`).
    Loose(usize),
    Other(usize, Near),
    /// A wall only the mode's special box meets (`ExtensionRuntime::special_walls`).
    Special(usize),
}

// ---- Multiplayer (docs/MULTIPLAYER.md, MONSTER_EXE_ANALYSIS.md 14.4) ----

fn wrap_pi_atan(a: f64) -> f64 {
    a.sin().atan2(a.cos())
}

/// One update for a remote truck: pose, controls and game units (feet, ft/s, radians, controls 0 to 1).
#[derive(Debug, Clone, Default)]
pub struct RemoteUpdate {
    pub truck: usize,
    pub pos: Option<[f64; 3]>,
    pub bvel: Option<[f64; 3]>,
    pub euler: Option<[f64; 3]>,
    pub steer: Option<f64>,
    pub throttle: Option<f64>,
    pub brake_rear: Option<f64>,
    pub brake_front: Option<f64>,
    pub gear: Option<i32>,
    pub auto_shift: Option<bool>,
    pub score: Option<f64>,
    pub seq: Option<u16>,
    /// A CP4 room's packet: who sent it, its tick, its older poses, when it arrived (ms).
    pub sender: Option<i64>,
    pub tick: Option<i64>,
    pub poses: Vec<cp4_sync::OldPose>,
    pub at_ms: Option<f64>,
}

/// A received hit (packet 0x27) on one of this machine's trucks.
#[derive(Debug, Clone, Copy)]
pub struct ReceivedHit {
    pub target: usize,
    pub source: usize,
    pub linear: [f64; 3],
    pub angular: [f64; 3],
    pub rtt: f64,
}

/// A debug or network command (`command`).
#[derive(Debug, Clone)]
pub enum Command {
    SavedRace,
    RestoreRace(SavedRace),
    /// A Parallel race's penalty total for a truck another machine owns (packet 0x2b).
    Penalty { truck: usize, total_ms: f64 },
    Remote(Vec<RemoteUpdate>),
    /// A remote truck's checkpoint report: the room protocol's `next` or the classic 0x0b's `crossed`.
    Split { truck: usize, next: Option<i64>, crossed: Option<i64>, split: f64 },
    Collision(ReceivedHit),
    Progress { truck: usize, segments: f64, total: f64 },
    StartPositions(Vec<Option<[f64; 3]>>),
    RaceStart,
    HandOver(usize),
    Weather(i32),
    Laps(f64),
    Reverse,
    /// With a level (0 to 2) that level is set; without one the levels go round (Ctrl+T).
    Autopilot(Option<u8>),
    /// With a value slew mode is switched on or off; without one it changes over (Ctrl+Y).
    Slew(Option<bool>),
    CpuStop,
    /// An online room's extension race: the owner's mode state (`mode`), and this machine deciding from now on or not
    /// (`modeAuthority`).
    Mode(serde_json::Value),
    ModeAuthority(bool),
    /// Another machine's trucks in a mode judged where each is driven (`modeOwn`), from its truck `from`.
    ModeOwn { state: serde_json::Value, from: i64 },
    /// Another machine's trucks' wheels (`wheelsOwn`): Loose Wheels' `net_own` shape, local indexes.
    WheelsOwn(serde_json::Value),
    /// Another machine's truck: which of its parts are off and hanging, by bit (`partsOwn`).
    PartsOwn { truck: usize, off: u32, hanging: u32 },
    /// The Crash Damage key: the destructible trucks' parts go by it too (`crashParts`).
    CrashParts(bool),
    /// A saved race's damage codes by truck, for their parts (`seedParts`).
    SeedParts(Vec<u32>),
}

/// What a command changed.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandResult {
    None,
    Bool(bool),
    Bools(Vec<bool>),
    Number(f64),
    Level(u8),
    Saved(Box<Option<SavedRace>>),
}

/// One truck of a saved race.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedTruck {
    pub pos: [f64; 3],
    pub bvel: [f64; 3],
    pub euler: [f64; 3],
    pub rates: [f64; 3],
    pub gear: i32,
    pub autopilot: bool,
    pub cnumber: usize,
    pub progress: f64,
    pub laps: u32,
    pub pass_count: u32,
    pub finished: bool,
    pub checkpoint: usize,
    pub race_time: f64,
    pub fastest_lap: f64,
    pub splits: Vec<f64>,
    pub lap_times: Vec<f64>,
}

/// The race as Monster Truck Madness 2's saved game keeps it (MONSTER_EXE_ANALYSIS.md 16, "Saved games").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedRace {
    pub clock: f64,
    pub start_time: f64,
    pub trucks: Vec<SavedTruck>,
    /// A .CPX race's state: each truck's penalties and the course it follows.
    pub cpx: Option<Vec<(f64, i64)>>,
}

impl Session {
    /// Put a truck where it is said to be, at rest in its angles (`placeTruck`).
    fn place_truck(&mut self, i: usize, pos: [f64; 3], euler: Option<[f64; 3]>) {
        let s = &mut self.trucks[i].state;
        s.pos = pos;
        if let Some(e) = euler {
            s.euler = e;
        }
        euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
        s.prev_pos = s.pos;
    }

    /// One update for a remote truck (`applyRemote`).
    fn apply_remote(&mut self, u: &RemoteUpdate) -> bool {
        let Some(t) = self.trucks.get_mut(u.truck) else { return false };
        if !t.remote {
            return false;
        }
        if let (RemotePolicy::Smooth, Some(seq)) = (self.remote_policy, u.seq) {
            // Sequence numbers are 16-bit and wrap: older means up to half the range behind.
            if let Some(last) = t.last_seq {
                let d = seq.wrapping_sub(last);
                if d == 0 || d >= 0x8000 {
                    return false;
                }
            }
            t.last_seq = Some(seq);
        }
        let drag = self.drag.is_some();
        let c = &mut t.state.controls;
        c.throttle = u.throttle.unwrap_or(0.0);
        c.brake_rear = u.brake_rear.unwrap_or(0.0);
        // The game sets both brakes from the rear one it sends.
        c.brake_front = u.brake_front.unwrap_or(c.brake_rear);
        c.steer = u.steer.unwrap_or(0.0);
        c.rear_steer = rear_steer(c.steer, drag);
        if let Some(g) = u.gear {
            c.gear = g;
        }
        if let Some(a) = u.auto_shift {
            t.params.auto_shift = a;
        }
        if let Some(v) = u.bvel {
            t.state.bvel = v;
        }
        if let (Some(score), Some(summit)) = (u.score.filter(|s| s.is_finite()), self.race.as_mut().and_then(|r| r.summit.as_mut())) {
            summit.trucks[u.truck].score = score;
        }
        if self.remote_policy == RemotePolicy::Cp4 {
            // The packet's body velocity until the pin's own takes over; the pose goes to the buffer.
            if let Some(v) = u.bvel {
                t.net_bvel = Some(v);
            }
            if let (Some(pos), Some(euler), Some(sync)) = (u.pos, u.euler, self.cp4_sync.as_mut()) {
                let at = u.at_ms.filter(|v| v.is_finite()).map_or(self.wall_now, |ms| ms / 1000.0);
                let p = cp4_sync::Packet { truck: u.truck, sender: u.sender.unwrap_or(u.truck as i64), tick: u.tick.unwrap_or(0), pos, euler, poses: u.poses.clone() };
                sync.receive(&p, at);
            }
            return true;
        }
        if self.remote_policy == RemotePolicy::Legacy {
            if let Some(e) = u.euler {
                let s = &mut t.state;
                for k in 0..3 {
                    s.euler[k] = wrap_pi_atan(e[k]);
                }
                euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
            }
            // 0x58e1f0: the position only when a second has passed since that truck's last snap.
            if let Some(pos) = u.pos {
                if t.last_snap.map_or(true, |l| self.time - l > 1.0) {
                    t.last_snap = Some(self.time);
                    self.place_truck(u.truck, pos, None);
                }
            }
            return true;
        }
        let Some(pos) = u.pos else { return true };
        let s = &t.state;
        let dp = [pos[0] - s.pos[0], pos[1] - s.pos[1], pos[2] - s.pos[2]];
        match u.euler {
            Some(e) if hypot3(dp[0], dp[1], dp[2]) <= REMOTE_SNAP_FT => {
                let de = [wrap_pi_atan(e[0] - s.euler[0]), wrap_pi_atan(e[1] - s.euler[1]), wrap_pi_atan(e[2] - s.euler[2])];
                t.blend = Some(Blend { dp, de, left: REMOTE_BLEND_S });
            }
            _ => {
                t.blend = None;
                self.place_truck(u.truck, pos, u.euler);
            }
        }
        true
    }

    /// A smoothed remote truck's step share of its error (`easeRemote`).
    fn ease_remote(&mut self, i: usize) {
        let dt = self.world.step;
        let t = &mut self.trucks[i];
        let Some(b) = t.blend.as_mut() else { return };
        if b.left <= 0.0 {
            return;
        }
        let share = min(dt, b.left) / REMOTE_BLEND_S;
        b.left -= dt;
        let s = &mut t.state;
        for k in 0..3 {
            s.pos[k] += b.dp[k] * share;
            s.euler[k] += b.de[k] * share;
        }
        euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
    }

    /// CP4's pin (18.2): before a step, a remote truck is put where its buffer says it is at playback + lead
    /// (`pinRemote`).
    fn pin_remote(&mut self, i: usize) {
        let Some(sync) = &self.cp4_sync else { return };
        let t = &mut self.trucks[i];
        if !sync.has(i) || (t.remote_computer && sync.age(i, self.wall_now) > cp4_sync::STALE_S) {
            return;
        }
        let Some(p) = sync.pin(i, self.wall_now) else { return };
        let s = &mut t.state;
        s.pos = p.pose.pos;
        s.euler = [wrap_pi_atan(p.pose.euler[0]), wrap_pi_atan(p.pose.euler[1]), p.pose.euler[2]];
        euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
        s.prev_pos = s.pos;
        let bvel = match p.pin_vel {
            Some(v) => Some(world_to_body(&s.matrix, &v)),
            None => t.net_bvel,
        };
        if let Some(v) = bvel {
            s.bvel = v;
        }
    }

    /// The pose a CP4 remote truck is drawn in (the playback time, with its correction).
    fn drawn_remote(&self, i: usize, snap: Snapshot) -> Snapshot {
        let Some(d) = self.cp4_sync.as_ref().and_then(|s| s.drawn(i, self.wall_now)) else { return snap };
        Snapshot { pos: d.pos, euler: d.euler, matrix: euler_matrix(d.euler[0], d.euler[1], d.euler[2]), ..snap }
    }

    /// Each frame before the steps: the hits received (0x27) fed into their trucks over APPLY_S.
    fn feed_hits(&mut self) {
        let wall_dt = self.wall_dt;
        for (i, h) in self.hit_net.iter_mut().enumerate() {
            let Some(p) = h.pending.as_mut() else { continue };
            let (fed, done) = cp4_sync::feed_hit(p, wall_dt);
            let s = &mut self.trucks[i].state;
            for k in 0..3 {
                s.bvel[k] += fed.dv[k];
            }
            // Body rates: x is q, y is r, z is p.
            s.rates[1] += fed.w[0];
            s.rates[2] += fed.w[1];
            s.rates[0] += fed.w[2];
            if done {
                h.pending = None;
            }
        }
    }

    /// After the steps: the hits this machine's trucks dealt the remote copies, one packet a victim (0x27).
    fn flush_hits(&mut self) -> Vec<NetHit> {
        let mut out = Vec::new();
        for i in 0..self.hit_net.len() {
            let h = &mut self.hit_net[i];
            let Some(source) = h.source.take() else { continue };
            let (lin, ang) = (h.lin, h.ang);
            h.lin = [0.0; 3];
            h.ang = [0.0; 3];
            let mass = truck_weight(&self.trucks[i].params) * INV_G;
            if hypot3(lin[0], lin[1], lin[2]) / mass < cp4_sync::SEND_MIN_DV {
                continue;
            }
            h.sent_at = self.wall_now;
            out.push(NetHit { target: i, source, linear: lin, angular: ang });
        }
        out
    }

    /// The end-of-frame poses of this machine's trucks, the victim's side of the hit check (16 kept).
    fn keep_hit_history(&mut self) {
        for (i, t) in self.trucks.iter().enumerate() {
            if t.remote {
                continue;
            }
            let h = &mut self.hit_net[i].history;
            h.push(OwnPose { at: self.wall_now, pos: t.state.pos, vel: body_to_world(&t.state.matrix, &t.state.bvel) });
            if h.len() > 16 {
                h.remove(0);
            }
        }
    }

    /// A received hit (0x27) on one of this machine's trucks: the mirror rule, the hit check and the budget.
    fn take_hit(&mut self, hit: &ReceivedHit) -> bool {
        let Some(sync) = &self.cp4_sync else { return false };
        let (target, source) = (hit.target, hit.source);
        let (Some(t), Some(from)) = (self.trucks.get(target), self.trucks.get(source)) else { return false };
        if t.remote || !from.remote {
            return false;
        }
        let now = self.wall_now;
        if now - self.hit_net[source].contact_at < cp4_sync::MIRROR_S {
            return false;
        }
        let drawn_time = sync.playback(source, now);
        let lead = sync.lead(source);
        let history: Option<HitHistory> = cp4_sync::hit_history(
            &self.hit_net[target].history,
            |time| sync.at(source, time),
            sync.span(source),
            now,
            drawn_time,
            drawn_time + lead,
            sync.applied_delay(source, now),
            lead,
            if hit.rtt > 0.0 && hit.rtt < 1.0 { hit.rtt } else { 0.0 },
            [truck_radius(&t.params), truck_radius(&from.params)],
            self.world.world_ft,
        );
        let mass = truck_weight(&t.params) * INV_G;
        let inertia = t.params.inertia;
        let h = &mut self.hit_net[target];
        let Some(judged) = cp4_sync::judge_hit(hit.linear, hit.angular, mass, inertia, history, true, &mut h.budget, now) else { return false };
        let p = h.pending.get_or_insert(Hit::default());
        for k in 0..3 {
            p.dv[k] += judged.dv[k];
            p.w[k] += judged.w[k];
        }
        true
    }

    /// 0x26 out (18.1): for each truck this machine owns, what CP4 sends, when it changes (`progressOut`). A race: at
    /// each pass, the passes (to 90) and the total of the laps closed before it, and on a pass that closes a lap a
    /// second 0x26 right after with that lap in the total (CP4 24f00f80, reply_to_kmaster_online_rooms_5.md Q2). A drag
    /// lane: 1 prestaged, 2 staged (through the 0.5 s tree), 3 its lane has gone green, 4 and on the beams after the
    /// start, the disqualification's code (95, the re-run, only for a truck this machine owns: Q4), and at the finish
    /// the elapsed time. Never in a Summit Rumble.
    fn progress_out(&mut self) -> Option<Vec<NetProgress>> {
        let race = self.race.as_ref()?;
        if race.summit.is_some() || (!race_started(race) && self.drag.is_none()) {
            return None;
        }
        let mut out = Vec::new();
        for (i, t) in self.trucks.iter().enumerate() {
            if t.remote {
                continue;
            }
            let rt = &race.trucks[i];
            let now;
            if let Some(drag) = &self.drag {
                let Some(l) = drag.lanes.get(t.lane) else { continue };
                if l.empty {
                    continue;
                }
                let code = l.dq.map(|d| d.code()).or(if l.rerun { Some(drag_race::out_code::RERUN) } else { None });
                // Code 3 once the lane has gone green (the tree's 0.5 s run out; no lane offset online), not while it
                // runs.
                let segments = code.unwrap_or(if l.state >= staged::LAUNCHED {
                    4 + l.next as u32 + if l.et.is_some() { 1 } else { 0 }
                } else if l.state >= staged::STAGED && drag.phase == DragPhase::Go {
                    3
                } else {
                    l.state as u32
                });
                now = SentProgress { segments, total: l.et.unwrap_or(0.0), pass_count: 0, laps: 0 };
            } else {
                let last = self.sent_progress[i];
                if last.is_some_and(|l| l.pass_count == rt.pass_count) {
                    continue;
                }
                if last.is_none() && rt.pass_count == 0 {
                    self.sent_progress[i] = Some(SentProgress { segments: 0, total: 0.0, pass_count: 0, laps: 0 });
                    continue;
                }
                // The total before this pass's lap closed: the lap the pass closed is left out, as CP4 sends it.
                let closed = rt.laps > last.map_or(0, |l| l.laps);
                let total = if closed { rt.race_time - rt.lap_times.last().copied().unwrap_or(0.0) } else { rt.race_time };
                let p = SentProgress { segments: rt.pass_count.min(90), total, pass_count: rt.pass_count, laps: rt.laps };
                self.sent_progress[i] = Some(p);
                out.push(NetProgress { truck: i, segments: p.segments, total: p.total });
                // Then the lap closes, and the total with it goes out at once (the receiver sets it, so it corrects
                // the first).
                if closed {
                    out.push(NetProgress { truck: i, segments: p.segments, total: rt.race_time });
                }
                continue;
            }
            let last = self.sent_progress[i];
            if last.is_some_and(|l| l.segments == now.segments && l.total == now.total) {
                continue;
            }
            if last.is_none() && now.segments == 0 && now.total == 0.0 {
                self.sent_progress[i] = Some(now);
                continue;
            }
            self.sent_progress[i] = Some(now);
            out.push(NetProgress { truck: i, segments: now.segments, total: now.total });
        }
        if out.is_empty() { None } else { Some(out) }
    }

    /// 0x26 in (18.1): a remote truck's passes and total from its owner, set (not added); on a drag strip its lane's
    /// staging, launch, finish time or disqualification (`takeProgress`).
    fn take_progress(&mut self, truck: usize, segments: f64, total: f64) -> bool {
        let Some(t) = self.trucks.get(truck) else { return false };
        let Some(race) = self.race.as_mut() else { return false };
        if !t.remote || truck >= race.trucks.len() || race.summit.is_some() {
            return false;
        }
        let seg = max(0.0, if segments.is_finite() { segments.trunc() } else { 0.0 }) as u32;
        let time = if total.is_finite() { total } else { 0.0 };
        if let Some(drag) = self.drag.as_mut() {
            let clock = drag.clock;
            let Some(l) = drag.lanes.get_mut(t.lane) else { return false };
            if seg >= 91 {
                l.dq = if seg == drag_race::out_code::RERUN { None } else { Some(Dq::of_code(seg).unwrap_or(Dq::OutOfLane)) };
                if seg == drag_race::out_code::RERUN {
                    l.rerun = true;
                }
            } else {
                let state = if seg >= 4 {
                    staged::LAUNCHED
                } else if seg >= 2 {
                    staged::STAGED
                } else if seg >= 1 {
                    staged::PRESTAGED
                } else {
                    staged::NONE
                };
                if state >= staged::STAGED && l.staged_at.is_none() {
                    l.staged_at = Some(clock);
                }
                l.state = state;
                if seg >= 4 {
                    l.next = (seg as usize - 4).min(l.beams.gates.len());
                }
            }
            if time > 0.0 {
                l.et = Some(time);
                if l.lap_times.is_empty() {
                    l.lap_times = vec![time];
                    l.best = Some(time);
                }
            }
            return true;
        }
        let rt = &mut race.trucks[truck];
        rt.pass_count = seg.min(90);
        if time > 0.0 {
            rt.race_time = time;
        }
        true
    }

    /// What a truck this machine owns sends (the 0x02 fields, game units) (`netState`).
    pub fn net_state(&self, i: usize) -> NetState {
        let t = &self.trucks[i];
        let (s, c) = (&t.state, &t.state.controls);
        NetState {
            truck: i,
            pos: s.pos,
            bvel: s.bvel,
            euler: s.euler,
            steer: c.steer,
            throttle: c.throttle,
            brake_rear: c.brake_rear,
            brake_front: c.brake_front,
            gear: c.gear,
            auto_shift: t.params.auto_shift,
            score: self.race.as_ref().and_then(|r| r.summit.as_ref()).map_or(0.0, |s| s.trucks[i].score),
            // CP3's and CP4's sender tick, 25 a second from the start of the session (never 0).
            tick: (self.time / cp4_sync::T).floor() as i64 + 1,
        }
    }

    /// A remote truck's checkpoint report and its split (`remoteSplit`): the classic 0x0b's `crossed`, the checkpoint
    /// just crossed (MONSTER.EXE and CP4, reply_to_kmaster_online_rooms_7.md 1a), or the room protocol's `next`, the
    /// one the truck heads for now; either way it must be this truck's next pass.
    fn remote_split(&mut self, truck: usize, next: Option<i64>, crossed: Option<i64>, split: f64) -> bool {
        let Some(race) = self.race.as_mut() else { return false };
        if race.summit.is_some() || !self.trucks.get(truck).is_some_and(|t| t.remote) {
            return false;
        }
        let n = race.checkpoints.len();
        let Some(rt) = race.trucks.get_mut(truck) else { return false };
        if rt.finished {
            return false;
        }
        // CP4's bounds (1e7a2579, reply_to_kmaster_online_rooms_5.md): a checkpoint below 100 and the truck's lap
        // below 20.
        let Some(number) = crossed.or(next) else { return false };
        if !(0..100).contains(&number) || rt.laps >= 20 {
            return false;
        }
        if n == 0 {
            return false;
        }
        let nn = n as i64;
        let ours = if crossed.is_some() { rt.checkpoint as i64 == number } else { ((rt.checkpoint as i64 + 1) % nn) == ((number % nn) + nn) % nn };
        if !ours {
            return false;
        }
        rt.splits.push(if split.is_finite() { split } else { 0.0 });
        rt.checkpoint += 1;
        rt.passed = rt.laps as usize * n + rt.checkpoint;
        if rt.checkpoint >= n {
            let lap = rt.splits.iter().fold(0.0, |a, x| a + x);
            rt.race_time += lap;
            rt.lap_times.push(lap);
            if rt.fastest_lap == 0.0 || lap < rt.fastest_lap {
                rt.fastest_lap = lap;
            }
            rt.laps += 1;
            rt.checkpoint = 0;
            rt.splits.clear();
            if rt.laps >= rt.finish_lap {
                rt.finished = true;
            }
        }
        true
    }

    /// The race as MTM2's saved game keeps it; None outside a circuit, rally or Rumble (`savedRace`).
    pub fn saved_race(&self) -> Option<SavedRace> {
        let race = self.race.as_ref()?;
        if self.drag.is_some() {
            return None;
        }
        Some(SavedRace {
            clock: race.clock,
            start_time: race.start_time,
            trucks: self
                .trucks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let (st, rt) = (&t.state, &race.trucks[i]);
                    SavedTruck {
                        pos: st.pos,
                        bvel: st.bvel,
                        euler: st.euler,
                        rates: st.rates,
                        gear: st.controls.gear,
                        autopilot: t.autopilot,
                        cnumber: st.ap.segment,
                        progress: rt.progress,
                        laps: rt.laps,
                        pass_count: rt.pass_count,
                        finished: rt.finished,
                        checkpoint: rt.checkpoint,
                        race_time: rt.race_time,
                        fastest_lap: rt.fastest_lap,
                        splits: rt.splits.clone(),
                        // A Rumble keeps its score where a race keeps its first lap's time (+0xf50).
                        lap_times: match &race.summit {
                            Some(s) => vec![s.trucks[i].score],
                            None => rt.lap_times.clone(),
                        },
                    }
                })
                .collect(),
            cpx: self.cpx_rules.as_ref().map(|_| {
                self.trucks.iter().enumerate().map(|(i, t)| (self.penalties.as_ref().map_or(0.0, |p| p.totals[i]), t.course_index)).collect()
            }),
        })
    }

    /// Put a saved race back: each truck where it was, as fast, with its laps and times (`restoreRace`).
    pub fn restore_race(&mut self, saved: &SavedRace) -> bool {
        for (i, &(penalty, course)) in saved.cpx.iter().flatten().enumerate() {
            if let Some(p) = self.penalties.as_mut() {
                p.set(i, penalty);
            }
            if let Some(t) = self.trucks.get_mut(i) {
                if let Some(lead) = t.lead_in.filter(|l| course == l.then_index) {
                    if let Some(ap) = t.ap.as_mut() {
                        ap.course = lead.then;
                    }
                    t.lead_in = None;
                    t.course_index = course;
                }
            }
        }
        // A saved race's load restarts the tide (CP4_ENGINE_UPDATES.md 7.4).
        if let Some(tide) = self.tide.as_mut() {
            reset_tide(tide);
            self.tide_calls = 0;
            self.world.ground.terrain_ground_mut().water_level_ft = tide_level_ft(tide);
        }
        // And CP4's keyframed models' clock (20.3).
        if self.kf_any {
            self.kf_calls = 0;
            self.pose_keyframed(0.0);
        }
        self.modern_ramps.fill(ModernRampState::default());
        self.modern_calls = 0;
        let Some(race) = self.race.as_mut() else { return false };
        if self.drag.is_some() {
            return false;
        }
        let n = race.checkpoints.len();
        if saved.clock.is_finite() {
            race.clock = saved.clock;
        }
        if saved.start_time.is_finite() && saved.start_time > 0.0 {
            race.start_time = saved.start_time;
        }
        for (i, v) in saved.trucks.iter().enumerate() {
            let (Some(t), true) = (self.trucks.get_mut(i), i < race.trucks.len()) else { continue };
            let rt = &mut race.trucks[i];
            let st = &mut t.state;
            let num = |x: f64| if x.is_nan() { 0.0 } else { x };
            for k in 0..3 {
                st.pos[k] = num(v.pos[k]);
                st.bvel[k] = num(v.bvel[k]);
                st.euler[k] = num(v.euler[k]);
                st.rates[k] = num(v.rates[k]);
            }
            euler_to_matrix(st.euler[0], st.euler[1], st.euler[2], &mut st.matrix);
            st.controls.gear = v.gear;
            st.ap.segment = v.cnumber;
            rt.progress = v.progress;
            rt.laps = v.laps;
            rt.pass_count = v.pass_count;
            rt.checkpoint = if n > 0 { v.checkpoint.min(n - 1) } else { 0 };
            rt.passed = rt.laps as usize * n + rt.checkpoint;
            rt.finished = v.finished;
            rt.splits = v.splits.iter().take(rt.checkpoint).copied().collect();
            match race.summit.as_mut() {
                Some(s) => s.trucks[i].score = v.lap_times.first().copied().filter(|x| !x.is_nan()).unwrap_or(0.0),
                None => {
                    rt.lap_times = v.lap_times.iter().take(rt.laps as usize).copied().collect();
                    rt.race_time = rt.lap_times.iter().fold(0.0, |a, x| a + x);
                    rt.fastest_lap = if v.fastest_lap != 0.0 && !v.fastest_lap.is_nan() {
                        v.fastest_lap
                    } else if rt.lap_times.is_empty() {
                        0.0
                    } else {
                        rt.lap_times.iter().copied().fold(f64::INFINITY, min)
                    };
                }
            }
            t.previous = truck_snapshot(t);
        }
        // Restored after GO: the countdown's gears are not set again.
        if race_started(race) {
            self.started = true;
        }
        true
    }

    /// A debug or network command; returns the new state of what it changed (`command`).
    pub fn command(&mut self, cmd: Command) -> CommandResult {
        match cmd {
            Command::SavedRace => CommandResult::Saved(Box::new(self.saved_race())),
            // One naming a truck this machine owns is ignored (reply_to_kmaster_online_rooms_5.md Q8).
            Command::Penalty { truck, total_ms } => match self.penalties.as_mut() {
                Some(p) if self.trucks.get(truck).is_some_and(|t| t.remote) => {
                    p.set(truck, total_ms);
                    CommandResult::Number(p.totals.get(truck).copied().unwrap_or(0.0))
                }
                _ => CommandResult::None,
            },
            Command::RestoreRace(saved) => CommandResult::Bool(self.restore_race(&saved)),
            Command::Remote(updates) => CommandResult::Bools(updates.iter().map(|u| self.apply_remote(u)).collect()),
            Command::Split { truck, next, crossed, split } => CommandResult::Bool(self.remote_split(truck, next, crossed, split)),
            Command::Collision(hit) => CommandResult::Bool(self.take_hit(&hit)),
            Command::Progress { truck, segments, total } => CommandResult::Bool(self.take_progress(truck, segments, total)),
            Command::StartPositions(list) => {
                // 0x17: every truck's start position from the host, headings kept.
                for (i, pos) in list.into_iter().enumerate() {
                    if let (Some(p), true) = (pos, i < self.trucks.len()) {
                        self.place_truck(i, p, None);
                    }
                }
                CommandResult::Bool(true)
            }
            Command::RaceStart => {
                // 0x19: the first machine to finish the countdown starts everyone's race.
                match self.race.as_mut() {
                    Some(r) if !race_started(r) => {
                        r.clock = r.start_time;
                        CommandResult::Bool(true)
                    }
                    _ => CommandResult::Bool(false),
                }
            }
            Command::Mode(state) => CommandResult::Bool(self.with_extension(|e, s| e.apply_net(s, &state)).unwrap_or(false)),
            Command::ModeOwn { state, from } => CommandResult::Bool(self.with_extension(|e, s| e.apply_net_own(s, from, &state)).unwrap_or(false)),
            Command::WheelsOwn(list) => CommandResult::Bool(self.with_mutator(|m, s| m.apply_net_own(s, -1, &list)).unwrap_or(false)),
            Command::PartsOwn { truck, off, hanging } => {
                self.adopt_parts(truck, off, hanging);
                CommandResult::Bool(true)
            }
            Command::CrashParts(on) => {
                self.parts.set_enabled(on);
                CommandResult::Bool(true)
            }
            Command::SeedParts(codes) => {
                for (i, code) in codes.into_iter().enumerate() {
                    self.parts.seed(i, code);
                }
                CommandResult::Bool(true)
            }
            Command::ModeAuthority(owner) => {
                self.net_authority = Some(if owner { "owner" } else { "follower" }.to_string());
                CommandResult::Bool(true)
            }
            Command::HandOver(k) => {
                // A player left: their truck goes to the autopilot on every machine (not in a Summit Rumble).
                let Some(t) = self.trucks.get_mut(k) else { return CommandResult::Bool(false) };
                if !t.remote {
                    return CommandResult::Bool(false);
                }
                t.remote = false;
                let summit = self.race.as_ref().is_some_and(|r| r.summit.is_some());
                // An extension drives its own computer trucks without a course (Hockey, Tag).
                if (self.world.course.is_empty() && !self.world.has_extension) || summit {
                    return CommandResult::Bool(true);
                }
                t.autopilot = true;
                t.recovery.autopilot = true;
                if let Some(r) = self.race.as_mut() {
                    r.trucks[k].player = false;
                }
                CommandResult::Bool(true)
            }
            Command::Weather(w) => {
                // The grip changes at once (A section 2.3); snow's frozen water stays as it was set up.
                self.world.ground.terrain_ground_mut().weather = w;
                CommandResult::Number(w as f64)
            }
            Command::Laps(v) => {
                // The console's `laps`: the race's length from now on, for every truck still racing.
                let Some(r) = self.race.as_mut() else { return CommandResult::None };
                if r.summit.is_some() {
                    return CommandResult::None;
                }
                let laps = if v.is_finite() { (v.trunc() as i64).max(1) as u32 } else { 1 };
                r.laps = laps;
                for t in r.trucks.iter_mut() {
                    if !t.finished {
                        t.finish_lap = laps;
                    }
                }
                CommandResult::Number(laps as f64)
            }
            Command::Reverse => {
                self.reversed = !self.reversed;
                CommandResult::Bool(self.reversed)
            }
            Command::Autopilot(level) => {
                // A player who left the race (Leave and watch) cannot take the wheel back.
                if self.trucks[0].left {
                    return CommandResult::Level(self.trucks[0].ap_level);
                }
                let next = match level {
                    Some(l) if l <= 2 => l,
                    _ => (self.trucks[0].ap_level + 1) % 3,
                };
                CommandResult::Level(self.set_autopilot_level(next))
            }
            Command::Slew(v) => {
                self.gold.slew = v.unwrap_or(!self.gold.slew);
                CommandResult::Bool(self.gold.slew)
            }
            Command::CpuStop => {
                // Z mode's X: the computer trucks stop driving, and drive again on the next press.
                if self.trucks.len() > 1 && !self.trucks.iter().any(|t| t.remote) {
                    self.gold.cpu_stopped = !self.gold.cpu_stopped;
                    CommandResult::Bool(self.gold.cpu_stopped)
                } else {
                    CommandResult::None
                }
            }
        }
    }
}

// ---- Replies ----

impl Session {
    /// What the sound needs from a truck, over the steps since the last look; reset on reading (`soundOf`).
    fn sound_of(&mut self, i: usize) -> Sound {
        let g = &self.world.ground;
        let t = &mut self.trucks[i];
        let s = &t.state;
        let air = 4 - s.tires.iter().filter(|x| x.on_ground).count();
        let rolls = t.params.tire_radius_ft;
        // `slip`: the 4x4 Evolution model's wheelspin (0 under the other models).
        let slips = t.model.evo().map_or([0.0; 4], |p| p.state.slip);
        let tires: [TireSound; 4] = std::array::from_fn(|k| {
            let x = &s.tires[k];
            TireSound {
                on_ground: x.on_ground,
                grip: x.grip,
                force: x.force,
                spin: x.spin,
                surface: x.surface,
                lateral: x.lateral,
                slip: slips[k],
                v_lat: x.velocity[0],
                rolls,
            }
        });
        let m = &s.matrix;
        let weather = g.weather();
        let in_water = in_water_for_sound(s, g, weather);
        // What the truck's effects take it to stand on: the type most of its tires on the ground stand on (ties to the
        // lower tire), else the terrain under the body.
        let mut counts: Vec<(i32, u32)> = Vec::new();
        for x in &s.tires {
            if x.on_ground && x.surface >= 0 {
                let ty = surface_type(x.surface);
                match counts.iter_mut().find(|(k, _)| *k == ty) {
                    Some(c) => c.1 += 1,
                    None => counts.push((ty, 1)),
                }
            }
        }
        let (mut surface, mut most) = (None, 0);
        for &(ty, n) in &counts {
            if n > most {
                surface = Some(ty);
                most = n;
            }
        }
        let surface = surface.unwrap_or_else(|| surface_type(g.surface(s.pos[0], s.pos[1] + 100.0, s.pos[2])));
        let out = Sound {
            weather,
            in_water,
            vy: m[3] * s.bvel[0] + m[4] * s.bvel[1] + m[5] * s.bvel[2],
            rpm: s.rpm,
            throttle: s.controls.throttle,
            brake: max(s.controls.brake_front, s.controls.brake_rear),
            gear: s.controls.gear,
            airborne: air,
            forward: s.bvel[2],
            speed: hypot3(s.bvel[0], s.bvel[1], s.bvel[2]),
            vx: s.bvel[0],
            bottoming: t.snd.bottoming,
            collide: t.snd.collide,
            crash: t.snd.crash,
            impact: t.snd.impact,
            hit: t.snd.hit,
            clearance: s.pos[1] - g.height(s.pos[0], s.pos[2]),
            splash: t.snd.splash,
            tires,
            surface,
            heli: s.heli_timer > 0.0,
            heli_teryl: t.heli_visual.is_some_and(|h| h.teryl),
            heli_pos: t.heli_visual.map(|h| h.pos),
        };
        t.snd = TruckSound::default();
        out
    }

    /// Whether truck `i`'s missed checkpoint stands: the race rules report a miss and the truck has left the
    /// checkpoint's reach without passing it (`miss_hold`).
    pub fn miss_stands(&self, i: usize) -> bool {
        self.race.as_ref().is_some_and(|r| r.trucks.get(i).is_some_and(|rt| rt.state == 3))
            && self.miss_holds.get(i).is_some_and(|h| h.reported())
    }

    /// What the race HUD and the results show (MONSTER_EXE_ANALYSIS.md 6, 11) (`raceView`).
    pub fn race_view(&self) -> Option<RaceView> {
        let race = self.race.as_ref()?;
        let drag = self.drag.as_ref();
        let since = if drag.is_some_and(|d| d.phase != DragPhase::Go) { -1.0 } else { race.clock - race.start_time };
        let lane_of = |i: usize| drag.and_then(|d| d.lanes.get(self.trucks[i].lane));
        // A Parallel race's order: finish time plus penalties (game/cpx-walls.js `parallelOrder`).
        let parallel_rows: Option<Vec<ParallelRow>> = self.penalties.as_ref().map(|p| {
            race.trucks
                .iter()
                .enumerate()
                .map(|(i, rt)| ParallelRow { i, finished: rt.finished, time: rt.race_time, penalty_ms: p.totals[i], progress: rt.passed as f64 + rt.progress })
                .collect()
        });
        let places: Option<Vec<u32>> = if drag.is_some() {
            Some(drag_places(
                &race.trucks
                    .iter()
                    .enumerate()
                    .map(|(i, rt)| PlaceRow { finished: rt.finished, race_time: rt.race_time, dq: lane_of(i).is_some_and(|l| l.dq.is_some() || l.rerun) })
                    .collect::<Vec<_>>(),
            ))
        } else {
            parallel_rows.as_ref().map(|rows| {
                let mut out = vec![0; rows.len()];
                for (k, r) in parallel_order(rows).iter().enumerate() {
                    out[r.i] = k as u32 + 1;
                }
                out
            })
        };
        let summit = race.summit.as_ref();
        Some(RaceView {
            started: since >= 0.0,
            countdown: match drag {
                Some(d) if d.phase != DragPhase::Go => {
                    if d.phase == DragPhase::Tree { TREE_S - d.tree } else { 3.0 }
                }
                _ => max(0.0, -since),
            },
            drag: drag.map(|d| DragView {
                phase: d.phase,
                phase_time: d.phase_time,
                lamps: self.trucks.iter().map(|t| drag_lamps(d, t.lane)).collect(),
                lane: self.trucks.iter().map(|t| t.lane).collect(),
            }),
            clock: max(0.0, since),
            penalties: self.penalties.as_ref().map(|p| (p.totals.clone(), self.penalty_events.len())),
            cpx_mode: self.cpx_mode,
            tide_ft: if self.tide.is_some() { self.world.ground.terrain_ground().water_level_ft } else { None },
            laps: race.laps,
            over: race.over,
            // A mode may show another truck's times (a Race & Rumble blocker sees its racer's).
            gap: if summit.is_some() || self.extension.as_ref().is_some_and(|e| !e.keeps_race()) {
                None
            } else {
                race_gap(&race.trucks, &self.crossings, self.extension.as_ref().map_or(0, |e| e.timing_truck(0)))
            },
            extension: self.extension.as_ref().map(|e| e.view(self, since)),
            summit: summit.map(|s| (max(0.0, race.round_seconds - since), s.trucks.iter().map(|t| t.state).collect())),
            trucks: race
                .trucks
                .iter()
                .enumerate()
                .map(|(i, rt)| RaceViewTruck {
                    place: places.as_ref().map_or(rt.place, |p| p[i]),
                    penalty_ms: self.penalties.as_ref().map_or(0.0, |p| p.totals[i]),
                    lost_on_penalties: parallel_rows.as_ref().is_some_and(|rows| lost_on_penalties(rows, &rows[i])),
                    dq: lane_of(i).and_then(|l| l.dq),
                    dq_line: lane_of(i).and_then(|l| l.line),
                    rerun: lane_of(i).is_some_and(|l| l.rerun),
                    reaction: lane_of(i).and_then(|l| l.reaction),
                    score: summit.map_or_else(|| self.extension.as_ref().map_or(0.0, |e| e.score(i)), |s| s.trucks[i].score),
                    laps: rt.laps,
                    lap: (rt.laps + 1).min(race.laps),
                    lap_time: if rt.finished { rt.lap_times.last().copied().unwrap_or(0.0) } else { max(0.0, since - rt.race_time) },
                    best: rt.fastest_lap,
                    last_lap: rt.lap_times.last().copied().unwrap_or(0.0),
                    led: self.laps_led[i],
                    race_time: rt.race_time,
                    finished: rt.finished,
                    missed: self.miss_stands(i) && !self.out_of_race(i),
                    checkpoint: if self.out_of_race(i) { 0 } else { rt.checkpoint },
                    out_of_race: self.out_of_race(i),
                })
                .collect(),
        })
    }

    /// After the player finishes: run the trucks still racing on, up to 240 s of race time, so each gets a time
    /// (MONSTER_EXE_ANALYSIS.md 5, "End of race"). `progress(count)` is called as the loading screen's bar moves on:
    /// 30 steps over the 240 s, as the game's (`finishRace`).
    pub fn finish_race(&mut self, mut progress: impl FnMut(u32)) -> Option<RaceView> {
        self.race.as_ref()?;
        // An extension race left early ends where it stands; one played on the race (Race & Rumble) runs on as a race does.
        if self.extension.as_ref().is_some_and(|e| !e.keeps_race()) {
            self.with_extension(|e, s| e.finish(s));
            return self.race_view();
        }
        let race = self.race.as_ref()?;
        let until = race.clock + FAST_SIMULATION_S;
        let from = race.clock;
        self.keep_previous = false;
        let mut shown = 0;
        let mut input = StepInput::default();
        loop {
            let race = self.race.as_ref().expect("a race");
            if !(race.clock < until) || race.trucks.iter().all(|rt| rt.finished) {
                break;
            }
            self.step(&mut input);
            let race = self.race.as_ref().expect("a race");
            let count = (loading_bar::FINISH_STEPS as f64).min((((race.clock - from) / FAST_SIMULATION_S) * loading_bar::FINISH_STEPS as f64).floor()) as u32;
            if count > shown {
                shown = count;
                progress(shown);
            }
        }
        self.keep_previous = true;
        for t in self.trucks.iter_mut() {
            t.previous = truck_snapshot(t);
        }
        self.with_extension(|e, s| e.finish(s));
        self.race_view()
    }

    /// Catch up with `seconds` of wall time; returns the states to interpolate between (`advance`). `wall_s` is the
    /// race screen's clock for this frame, seconds (a CP4 room's playback runs by it).
    pub fn advance(&mut self, seconds: f64, input: &mut StepInput, wall_s: Option<f64>) -> Advance {
        if let Some(w) = wall_s.filter(|w| w.is_finite()) {
            self.wall_dt = if self.wall_now != 0.0 { max(0.0, w - self.wall_now) } else { 0.0 };
            self.wall_now = w;
        }
        let cp4_net = self.remote_policy == RemotePolicy::Cp4;
        if cp4_net {
            let (now, dt) = (self.wall_now, self.wall_dt);
            if let Some(s) = self.cp4_sync.as_mut() {
                s.frame(now, dt);
            }
            self.feed_hits();
        }
        // An extension's key or menu choice is kept at once, so a tick that runs no step does not lose it (sim-worker.js
        // `advance`: `pendingAction = input.modeAction` before the steps). The sim thread clears the input after each
        // tick, so the Crash Damage key's repair in Combat took several presses.
        if let Some(a) = input.mode_action.take() {
            self.pending_action = Some(a);
        }
        // One-shot presses a tick with no step kept (a frame under 1/60 s): this tick's step takes them.
        let (su, sd, dm, heli) = self.carried;
        if let Some(k) = input.keys.as_mut() {
            k.shift_up |= su;
            k.shift_down |= sd;
            k.drive_mode |= dm;
        }
        input.helicopter |= heli;
        self.carried = (false, false, false, false);
        let step = self.world.step;
        let target = min(seconds, self.time + self.world.max_catch_up);
        let mut steps = 0;
        while self.time + step <= target {
            // The same sum the loop tests next: whether this step is its last.
            self.keep_previous = !(self.time + step + step <= target);
            if self.keep_previous {
                self.keep_boxes();
            }
            self.step(input);
            steps += 1;
        }
        self.keep_previous = true;
        if let Some(k) = input.keys {
            self.carried = (k.shift_up, k.shift_down, k.drive_mode, input.helicopter);
        } else {
            self.carried = (false, false, false, input.helicopter);
        }
        let hits = if cp4_net { Some(self.flush_hits()) } else { None };
        if cp4_net {
            self.keep_hit_history();
        }
        // CP4 sends one truck state a tick (18.2): only when this frame's steps reached a new tick.
        let net_tick = (self.time / cp4_sync::T).floor() as i64 + 1;
        let send_states = !cp4_net || Some(net_tick) != self.last_net_tick;
        self.last_net_tick = Some(net_tick);
        let boxes: Vec<BoxPose> = self
            .dirty
            .iter()
            .map(|&k| {
                let (b, m) = (&self.level_boxes[k], &self.box_meta[k]);
                let at_origin = |mut pos: [f64; 3], mm: &[f64; 9]| {
                    if let Some(o) = m.draw_offset {
                        for i in 0..3 {
                            pos[i] += mm[i * 3] * o[0] + mm[i * 3 + 1] * o[1] + mm[i * 3 + 2] * o[2];
                        }
                    }
                    pos
                };
                let (was, was_matrix) = &self.box_before[k];
                BoxPose { sit_index: m.sit_index, previous_pos: at_origin(*was, was_matrix), previous_matrix: *was_matrix, pos: at_origin(b.pos, &b.matrix), matrix: b.matrix, euler: b.euler }
            })
            .collect();
        self.keep_boxes();
        for &k in &self.dirty {
            self.dirty_flag[k] = false;
        }
        self.dirty.clear();
        let mut poses = Vec::with_capacity(self.trucks.len());
        for i in 0..self.trucks.len() {
            let current = truck_snapshot(&self.trucks[i]);
            let (previous, current) = if cp4_net && self.trucks[i].remote {
                // Drawn at the playback time, not where the pin and the lead put the physics.
                let c = self.drawn_remote(i, current);
                (c, c)
            } else {
                (self.trucks[i].previous, current)
            };
            let sound = self.sound_of(i);
            let t = &mut self.trucks[i];
            let damage = std::mem::take(&mut t.dmg);
            let touch = t.touch.take();
            poses.push(TruckReply { previous, current, sound, damage, touch });
        }
        let net = if self.world.online {
            Some(if send_states { (0..self.trucks.len()).filter(|&i| !self.trucks[i].remote).map(|i| self.net_state(i)).collect() } else { Vec::new() })
        } else {
            None
        };
        let net_progress = if cp4_net { self.progress_out() } else { None };
        Advance {
            alpha: (target - self.time) / step,
            time: self.time,
            steps,
            boxes,
            poses,
            race: self.race_view(),
            crush: self.crush_cars.iter().map(crush_share).collect(),
            reversed: self.reversed,
            ap_level: self.trucks[0].ap_level,
            slew: self.gold.slew,
            weather: self.world.ground.weather(),
            net,
            net_hits: hits.filter(|h| !h.is_empty()),
            net_progress,
            mode_net: if self.net_authority.as_deref() == Some("owner") { self.extension.as_ref().and_then(|e| e.net_state(self)) } else { None },
            // A mode that judges each truck where it is driven (Combat): this machine's trucks' state, from every machine.
            mode_own: if self.world.online { self.extension.as_ref().and_then(|e| e.net_own(self)) } else { None },
            // Online, Wheels damage: the wheels of the trucks this machine judges, for the others.
            wheels_own: if self.world.online { self.mutator.as_ref().and_then(|m| m.net_own(self)) } else { None },
            // Loose Wheels: each truck's wheels, the loose ones, the stubs and what came off (free roam too).
            wheels: self.mutator.as_ref().map(|m| m.view(self, 0.0)),
            parts: self.parts_view(),
            keyframe_clock: self.kf_any.then(|| max(0.0, (self.kf_clock - KF_TICK) / 65536.0 + (target - self.kf_tick_end))),
        }
    }
}

// ---- 4x4 Evolution 2's object paths and track script, the other games' drivers ----

impl Session {
    /// Puts a path's boxes where its runner says, their velocity from the move (so a truck is pushed as by a moving
    /// box) (`placePath`).
    fn place_path(&mut self, r: usize, still: bool) {
        let dt = self.world.step;
        let run = &self.path_runs[r];
        let pose = run.runner.pose(Some(&SessionPathGround(&self.world.ground)));
        for &k in &run.members {
            let meta = &self.box_meta[k];
            let (mut at, mut m) = (pose.pos, pose.matrix);
            if let (false, Some(a)) = (k == run.root, meta.attach.as_ref()) {
                let off = mat_vec(&pose.matrix, &a.pos);
                at = [pose.pos[0] + off[0], pose.pos[1] + off[1], pose.pos[2] + off[2]];
                m = mat_mul(&pose.matrix, &a.matrix);
            }
            // The box's centre: the model's origin less its draw offset, in the box's frame.
            let o = meta.draw_offset.unwrap_or([0.0; 3]);
            let c = mat_vec(&m, &[-o[0], -o[1], -o[2]]);
            let centre = [at[0] + c[0], at[1] + c[1], at[2] + c[2]];
            let b = &mut self.level_boxes[k];
            for i in 0..3 {
                b.vel[i] = if still { 0.0 } else { (centre[i] - b.pos[i]) / dt };
            }
            b.pos = centre;
            b.matrix = m;
            if !self.dirty_flag[k] {
                self.dirty_flag[k] = true;
                self.dirty.push(k);
            }
        }
    }

    /// Each path's step: placed where it moved to, or its boxes held still (the step's `pathRuns` loop).
    fn step_paths(&mut self) {
        let dt = self.world.step;
        for r in 0..self.path_runs.len() {
            let moved = {
                let ground = SessionPathGround(&self.world.ground);
                self.path_runs[r].runner.step(dt, Some(&ground))
            };
            if moved {
                self.place_path(r, false);
            } else {
                for &k in &self.path_runs[r].members {
                    self.level_boxes[k].vel = [0.0; 3];
                }
            }
        }
    }

    /// Whether a script condition holds (`conditionHolds`): a vehicle (`vehicleN`) inside a named trigger box, or a
    /// flag raised; another call holds not.
    fn condition_holds(&self, script: &Script, c: &crate::init::ScriptCondition) -> bool {
        let mut value = false;
        match (&c.call, &c.flag) {
            (Some(call), _) if call.name == "objectsIntersect" => {
                let arg = |k: usize| call.args.get(k).map_or(String::new(), |a| a.text().to_lowercase());
                let (a, b) = (arg(0), arg(1));
                let is_vehicle = |s: &str| s.strip_prefix("vehicle").is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
                let vehicle = if is_vehicle(&b) { Some(&b) } else if is_vehicle(&a) { Some(&a) } else { None };
                let other = if vehicle == Some(&b) { &a } else { &b };
                let truck = vehicle.and_then(|v| {
                    let n = js_number(&v[7..]);
                    if n >= 1.0 { self.trucks.get(n as usize - 1) } else { None }
                });
                if let (Some(t), Some(tr)) = (truck, script.triggers.get(other.as_str())) {
                    let p = t.state.pos;
                    let d = [p[0] - tr.pos[0], p[1] - tr.pos[1], p[2] - tr.pos[2]];
                    let m = &tr.matrix;
                    value = (0..3).all(|ax| (m[ax] * d[0] + m[3 + ax] * d[1] + m[6 + ax] * d[2]).abs() <= tr.size[ax] / 2.0);
                }
            }
            (_, Some(flag)) if !flag.is_empty() => value = script.flags.contains_key(&flag.to_lowercase()),
            _ => {}
        }
        if c.negate { !value } else { value }
    }

    /// The track's script, once a step (`stepScript`): every rule whose conditions hold (one with none, always) acts;
    /// `raise(flag, d)` queues a flag for `d` seconds, `once` (a frame), `forever` or `clear` (taken away), and the
    /// queue is taken in after the rules (0x44ff50), so a rule sees a flag from the next frame. The port acts on
    /// objectsIntersect, flags, start/stop/togglePathObject and Message; the rest (money, objectives, secrets, tides)
    /// is the career's.
    fn step_script(&mut self) {
        let Some(mut script) = self.script.take() else { return };
        let dt = self.world.step;
        // Flags of a while run down; one of a frame is gone (0x44ff50).
        script.flags.retain(|_, f| match f {
            ScriptFlag::Once => false,
            ScriptFlag::Seconds(left) => {
                *left -= dt;
                !(*left < 0.0)
            }
            ScriptFlag::Forever => true,
        });
        let mut said: Option<String> = None;
        let mut raised: Vec<(String, Option<ScriptFlag>)> = Vec::new();
        let mut path_calls: Vec<(String, f64)> = Vec::new();
        for rule in &script.rules {
            if !rule.conditions.iter().all(|c| self.condition_holds(&script, c)) {
                continue;
            }
            for action in &rule.actions {
                let arg = |k: usize| action.args.get(k).map(|a| a.text());
                match action.name.as_str() {
                    "raise" => {
                        let flag = arg(0).unwrap_or_default().to_lowercase();
                        let d = arg(1).unwrap_or_else(|| "once".into()).to_lowercase();
                        let f = match d.as_str() {
                            "forever" => Some(ScriptFlag::Forever),
                            "clear" => None,
                            "once" => Some(ScriptFlag::Once),
                            _ => {
                                let v = js_number(&d);
                                Some(ScriptFlag::Seconds(if v.is_nan() { 0.0 } else { v }))
                            }
                        };
                        raised.push((flag, f));
                    }
                    // Taken after the rules, in their order: no condition reads a path, so this is the JS's at once.
                    name @ ("startPathObject" | "stopPathObject" | "togglePathObject") => {
                        path_calls.push((name.to_string(), js_number(&arg(0).unwrap_or_else(|| "undefined".into()))));
                    }
                    "Message" => {
                        if let Some(text) = arg(0).filter(|t| !t.is_empty()) {
                            said = Some(text);
                        }
                    }
                    _ => {}
                }
            }
        }
        for (name, number) in path_calls {
            if let Some(run) = self.path_runs.iter_mut().find(|r| r.number == Some(number)) {
                match name.as_str() {
                    "startPathObject" => run.runner.start(),
                    "stopPathObject" => run.runner.stop(),
                    _ => run.runner.toggle(),
                }
            }
        }
        for (name, flag) in raised {
            match flag {
                Some(f) => {
                    script.flags.insert(name, f);
                }
                None => {
                    script.flags.remove(&name);
                }
            }
        }
        // A message is shown once while a rule keeps saying it.
        if said != script.last_message {
            if let Some(m) = &said {
                self.script_messages.push(m.clone());
            }
        }
        script.last_message = said;
        self.script = Some(script);
    }

    /// The track script's Message() lines since the last look (4x4 Evolution 2).
    pub fn take_script_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.script_messages)
    }

    /// 4x4 Evolution trees touched since the last look, one a tree, the fastest touch (`fallen`).
    pub fn take_fallen(&mut self) -> Vec<TreeHit> {
        std::mem::take(&mut self.fallen)
    }

    /// 4x4 Evolution's trees (docs/EVO2_EXE_ANALYSIS.md 2.5): a tree inside a truck's hull footprint is touched, every
    /// step it stays there, with the truck's velocity; the drawing leans it. The game then runs its truck-against-object
    /// response, whose figures for a tree are not traced, so here the truck does not feel it (`knockTree`). `s` is the
    /// truck's state as the nearest copy to the tree.
    fn knock_tree(
        fallen: &mut Vec<TreeHit>, footprint: &mut Option<[f64; 4]>, params: &Mtm2TruckParams, s: &Mtm2TruckState, b: &SimBox,
        id: &crate::init::TreeId,
    ) {
        let m = &s.matrix;
        let (dx, dy, dz) = (b.pos[0] - s.pos[0], b.pos[1] - s.pos[1], b.pos[2] - s.pos[2]);
        let x = m[0] * dx + m[3] * dy + m[6] * dz;
        let z = m[2] * dx + m[5] * dy + m[8] * dz;
        let f = *footprint.get_or_insert_with(|| {
            let pts: Vec<[f64; 3]> = if params.scrape_points.is_empty() { params.hubs.to_vec() } else { params.scrape_points.clone() };
            let ext = |k: usize, lo: bool| pts.iter().map(|p| p[k]).fold(if lo { f64::INFINITY } else { f64::NEG_INFINITY }, if lo { min } else { max });
            [ext(0, true) - 1.0, ext(0, false) + 1.0, ext(2, true) - 1.0, ext(2, false) + 1.0]
        });
        if x < f[0] || x > f[1] || z < f[2] || z > f[3] || dy.abs() > b.half[1] + 10.0 {
            return;
        }
        let v = [m[0] * s.bvel[0] + m[1] * s.bvel[1] + m[2] * s.bvel[2], m[6] * s.bvel[0] + m[7] * s.bvel[1] + m[8] * s.bvel[2]];
        let hit = TreeHit { id: id.clone(), pos: [b.pos[0], b.pos[1] - b.half[1], b.pos[2]], dir: v, speed: hypot2(v[0], v[1]) };
        match fallen.iter_mut().find(|h| h.id == *id) {
            None => fallen.push(hit),
            Some(h) if hit.speed > h.speed => *h = hit,
            _ => {}
        }
    }

    /// One step of an EVO computer driver (game/evo-driver.js): its controls, or its warp back to the line
    /// (`evoDrive`).
    fn evo_drive(&mut self, i: usize) {
        let dt = self.world.step;
        let point_of = |line: &crate::evo_driver::EvoAiLine, pos: &[f64; 3]| {
            let (mut best, mut bd) = (0, f64::INFINITY);
            for (k, p) in line.points.iter().enumerate() {
                let dd = (p[0] - pos[0]).powi(2) + (p[2] - pos[2]).powi(2);
                if dd < bd {
                    bd = dd;
                    best = k;
                }
            }
            best
        };
        // The humans' places on the line are looked up twice a second, not every step.
        let (clock, line) = {
            let d = self.trucks[i].evo_driver.as_ref().expect("an EVO driver");
            (d.clock, d.line.clone())
        };
        if self.trucks[i].evo_seen.as_ref().map_or(true, |seen| clock - seen.at >= 0.5) {
            let humans = (0..self.trucks.len())
                .filter(|&k| !self.trucks[k].autopilot || self.trucks[k].remote)
                .map(|k| (k, point_of(&line, &self.trucks[k].state.pos)))
                .collect();
            let others = (0..self.trucks.len()).filter(|&k| k != i).filter_map(|k| self.trucks[k].evo_driver.as_ref().map(|d| d.index)).collect();
            self.trucks[i].evo_seen = Some(EvoSeen { at: clock, humans, others });
        }
        let seen = self.trucks[i].evo_seen.take().expect("set above");
        let humans: Vec<EvoHuman> = seen.humans.iter().map(|&(k, index)| EvoHuman { pos: self.trucks[k].state.pos, index }).collect();
        let weather = match self.world.ground.weather() {
            weather::RAIN => Some(EvoWeather::Rain),
            weather::SNOW => Some(EvoWeather::Snow),
            _ => None,
        };
        let t = &mut self.trucks[i];
        let s = &mut t.state;
        let rear_steer_factor = match t.model.evo() {
            Some(p) if !p.params.evo.spec.rear_steer => 0.0,
            _ => 0.33,
        };
        let world = EvoWorld { weather, humans: &humans, others: &seen.others, length_ft: 2.0 * t.radius, rear_steer_factor };
        let view = EvoTruckView { pos: s.pos, heading: s.euler[2], speed: s.bvel[2], all_down: s.tires.iter().all(|w| w.on_ground) };
        let out = evo_drive_step(t.evo_driver.as_mut().expect("an EVO driver"), &view, &world, dt);
        t.evo_seen = Some(seen);
        let c = &mut s.controls;
        if let Some(warp) = out.warp {
            s.pos[0] = warp.pos[0];
            s.pos[1] = max(warp.pos[1], self.world.ground.height(warp.pos[0], warp.pos[2]) + 10.0);
            s.pos[2] = warp.pos[2];
            s.euler = [0.0, 0.0, warp.heading];
            euler_to_matrix(s.euler[0], s.euler[1], s.euler[2], &mut s.matrix);
            s.rates = [0.0; 3];
            s.bvel = [0.0, 0.0, warp.speed];
            s.controls.gear = gear::FIRST;
            return;
        }
        c.steer = out.steer;
        c.rear_steer = out.rear_steer;
        if out.reverse {
            c.gear = gear::REVERSE;
        } else if c.gear == gear::REVERSE || c.gear == gear::PARK || c.gear == gear::NEUTRAL {
            c.gear = gear::FIRST;
        }
        c.throttle = out.throttle;
        c.brake_front = out.brake;
        c.brake_rear = out.brake;
        if let TruckModel::Evo(p) = &mut t.model {
            p.state.handbrake = out.handbrake;
        }
    }

    /// One step of a CPR car's autopilot; `player` for the aids' dry run (`cprDrive`).
    fn cpr_drive(&mut self, i: usize, player: bool) -> Option<crate::cpr_driver::CprAp> {
        let others: Vec<CprOther> = (0..self.trucks.len())
            .filter(|&k| k != i)
            .map(|k| {
                let s = &self.trucks[k].state;
                CprOther { pos: s.pos, speed: hypot2(s.bvel[0], s.bvel[2]) }
            })
            .collect();
        let dt = self.world.step;
        let t = &mut self.trucks[i];
        let draft = t.model.cpr().map_or(1.0, |p| p.state.draft);
        let figures = t.cpr_figures?;
        let ctx = CprDriveContext { car: &figures, dt, mu: cpr::cpr_mu, others: &others, player, dry_run: player };
        t.cpr_driver.as_mut()?.step(&mut t.state, draft, &ctx)
    }
}

#[cfg(test)]
mod neural_perf_tests {
    use super::*;

    #[test]
    fn fast_wrap_delta_matches_original_bits() {
        let mut s = 0x1234_5678_9abc_def1u64;
        for &wf in &[8192.0f64, 4096.0, 512.0, 1234.5] {
            for k in 0..20000 {
                s ^= s << 13; s ^= s >> 7; s ^= s << 17;
                let u = (s >> 11) as f64 / (1u64 << 53) as f64;
                let d = (u * 4.0 - 2.0) * wf + (k as f64) * 0.001;
                assert_eq!(wrap_delta_fast(d, wf).to_bits(), wrap_delta(d, wf).to_bits(), "wf={wf} d={d}");
            }
            for &d in &[-wf / 2.0, 0.0, -0.0, wf / 2.0, wf, -wf, 2.0 * wf] {
                assert_eq!(wrap_delta_fast(d, wf).to_bits(), wrap_delta(d, wf).to_bits(), "boundary wf={wf} d={d}");
            }
        }
    }
}

#[cfg(test)]
mod ground_box_surface_tests {
    use super::*;
    use openphotex_sim::mtm2::world::ground::create_terrain_ground;
    use openphotex_sim::mtm2::world::terrain::create_terrain;

    #[test]
    fn ground_box_top_words_read_the_top_face_of_each_cell_with_a_box() {
        use openphotex_sim::mtm2::world::surface::GroundBoxTops;
        let n = 4;
        let ra0 = [100u16, 0, 0, 0];
        let ra1 = [110u16, 0, 0, 0];
        let tops = |cl0: Option<&[u8]>| GroundBoxTops::new(&ra0, &ra1, cl0, 2, 0.0, 2.0).map(|b| b.words);
        assert_eq!(tops(None), Some(vec![0, 0, 0, 0]));
        let mut cl0 = vec![0u8; n * 12];
        cl0[8] = 0x01;
        cl0[9] = 0x40;
        cl0[10] = 0x02;
        cl0[11] = 0x40;
        assert_eq!(tops(Some(&cl0)), Some(vec![0x4001, 0, 0, 0]));
        let mut narrow = vec![0u8; n * 6];
        narrow[4] = 1;
        assert_eq!(tops(Some(&narrow)), Some(vec![1, 0, 0, 0]));
        assert_eq!(GroundBoxTops::new(&[0; 4], &[0; 4], Some(&cl0), 2, 0.0, 2.0), None);
    }

    // MONSTER.EXE 0x502210: a cell's ground box is the point's where the box's bottom is below it, whatever the ground
    // under it; a box overhead (a bridge over water) is not.
    #[test]
    fn a_ground_box_under_the_point_uses_its_top_texture_instead_of_deep_water() {
        // 20 ft terrain, water level 25 ft: cells without a box are deep water (1300).
        let terrain = create_terrain(vec![10u8; 4], Some(25.0), 2).unwrap();
        let map = create_surface_map(vec![0u16; 4], vec![200, 400], 2).unwrap();
        let mut ra0 = vec![0u16; 4];
        let mut ra1 = vec![0u16; 4];
        // Cell 0: box 200..220 ft, far above the terrain; cell 1: box 0..4 ft, far below it; cell 2: box 20..22 ft.
        ra0[0] = 100;
        ra1[0] = 110;
        ra0[1] = 0;
        ra1[1] = 2;
        ra0[2] = 10;
        ra1[2] = 11;
        let mut cl0 = vec![0u8; 4 * 12];
        for cell in [0usize, 1] {
            cl0[cell * 12 + 8] = 1;
        }
        let mut ground = create_terrain_ground(terrain, Some(map), 0, Some(25.0), &MTM2_RULES);
        ground.set_ground_boxes(&ra0, &ra1, Some(&cl0), 2, 0.0, 2.0);
        assert_eq!(ground.surface(1.0, 300.0, 1.0), 400, "on a box far above the ground");
        assert_eq!(ground.surface(1.0, 21.0, 1.0), 1300, "in the water under a box overhead");
        assert_eq!(ground.surface(33.0, 300.0, 1.0), 400, "box far below the ground");
        assert_eq!(ground.surface(1.0, 300.0, 33.0), 200, "box at the ground, default top texture 0 -> Dirt 200");
        assert_eq!(ground.surface(33.0, 300.0, 33.0), 1300, "no box: deep water");
    }

    #[test]
    fn the_session_takes_cl0_and_uses_box_top_texture_in_water() {
        let mut ra0 = vec![0u8; 65536];
        let mut ra1 = vec![0u8; 65536];
        let idx = 15 * 256 + 15;
        ra0[idx] = 100;
        ra1[idx] = 110;
        let mut cl0 = vec![0u8; 65536 * 12];
        cl0[idx * 12 + 8] = 1;
        let init = serde_json::json!({
            "heights": vec![10u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![200i32, 400],
            "ra0": ra0, "ra1": ra1, "cl0": cl0, "waterLevelFt": 25.0,
            "weather": 0, "difficulty": 1,
            "trucks": [{ "truck": {}, "start": { "pos": [500, 25, 500], "heading": 0 }, "autopilot": false }],
        });
        let s = Session::new(serde_json::from_value(init).unwrap()).unwrap();
        assert_eq!(s.world.ground.surface(500.0, 300.0, 500.0), 400);
        assert_eq!(s.world.ground.surface(500.0, 21.0, 500.0), 1300, "under the box");
        assert_eq!(s.world.ground.surface(500.0, 300.0, 300.0), 1300);
    }
}

#[cfg(test)]
mod mesh_limit_tests {
    use super::mesh_limit_drop;

    #[test]
    fn the_meshes_count_down_to_a_foot_under_the_origin_or_the_lowest_wheel_centre_if_that_is_higher() {
        let at = |y: f64| [[2.5, y, 4.0], [-2.5, y, 4.0], [2.5, y, -4.0], [-2.5, y, -4.0]];
        // A 4x4 Evolution 1 rally car (SAXO.TRK): hubs 0.5 ft over its origin, so the limit is over the origin.
        assert_eq!(mesh_limit_drop(&at(0.5)), -0.5);
        // A stock Evolution truck (CBLS24.TRK): 0.7 ft under.
        assert_eq!(mesh_limit_drop(&at(-0.7)), 0.7);
        // Hubs a foot or more under the origin keep the JS's foot (Evolution 2's AMT.TRK, a monster truck).
        assert_eq!(mesh_limit_drop(&at(-1.1)), 1.0);
        assert_eq!(mesh_limit_drop(&at(-3.8)), 1.0);
        // The lowest of the four decides.
        let mut mixed = at(0.5);
        mixed[2][1] = -0.4;
        assert_eq!(mesh_limit_drop(&mixed), 0.4);
    }
}

#[cfg(test)]
mod heli_drop_tests {
    use super::*;

    fn rescue_session() -> Session {
        let init = serde_json::json!({
            "heights": vec![50u8; 65536], "clr": vec![0u16; 65536], "textureValues": vec![0i32; 64],
            "weather": 0, "difficulty": 1,
            "trucks": [{ "truck": {}, "start": { "pos": [500, 110, 500], "heading": 0 }, "autopilot": false }],
        });
        Session::new(serde_json::from_value(init).unwrap()).unwrap()
    }

    #[test]
    fn preview_tracks_the_player_without_calling_and_locks_at_pickup() {
        let mut s = rescue_session();
        assert_eq!(s.helicopter_drop(), Some([500.0, 100.0, 500.0]));
        s.trucks[0].state.pos[0] += 40.0;
        s.gold.slew = true;
        assert_eq!(s.helicopter_drop(), None);
        s.gold.slew = false;
        let predicted = s.helicopter_drop().unwrap();
        assert_eq!(predicted, [540.0, 100.0, 500.0]);
        assert_eq!(s.heli_calls, 0);
        s.call_helicopter(0);
        assert_eq!(s.trucks[0].flight.as_ref().unwrap().path.drop, predicted);
        s.trucks[0].state.pos[0] += 40.0;
        assert_eq!(s.helicopter_drop(), Some(predicted));
    }

    #[test]
    fn rescue_passes_over_a_thin_model_and_matches_the_preview() {
        let mut s = rescue_session();
        // Nearest point to the truck is (700, 500); the rescue is 200 ft back along the course, at (700, 300).
        s.world.course = vec![CourseSegment::Straight(CourseStraight {
            ctype: 1, cspeed_type: 0, start: [700.0, 100.0, 0.0], end: [700.0, 100.0, 1000.0],
            dec_point: 0.0, speed: 0.0, speed_limit: 0.0, track_width: 0.0, last_entry: false,
        })];
        let mut model = create_box(&[603.0, 150.0, 397.0], &[0.2, 100.0, 40.0], 0.0, &[0.0, 0.0, 0.2]);
        s.world.walls.push(model.clone());
        s.world.wall_tree.push(None);
        // A taller model outside the sweep cannot raise the path.
        model.pos = [600.0, 500.0, 600.0];
        s.world.walls.push(model);
        s.world.wall_tree.push(None);
        let path = s.helicopter_path().unwrap();
        assert_eq!(s.helicopter_drop(), Some(path.drop));
        let vertices: Vec<_> = path.vertices().collect();
        assert_eq!(vertices[0], [500.0, 110.0, 500.0]);
        assert_eq!(vertices.last(), Some(&[700.0, 108.0, 300.0]));
        assert!((208.0..235.0).contains(&vertices[1][1]));
        s.call_helicopter(0);
        let mut crossed = false;
        for _ in 0..2000 {
            if s.trucks[0].flight.is_none() {
                break;
            }
            assert_eq!(s.helicopter_path().as_ref(), Some(&path));
            s.fly_truck(0);
            let [x, h, _] = s.trucks[0].state.pos;
            if (588.0..=618.0).contains(&x) {
                assert!(h >= 208.0);
                crossed = true;
            }
        }
        assert!(crossed);
        assert_eq!(s.trucks[0].state.pos, [700.0, 108.0, 300.0]);
    }

    #[test]
    fn rescue_never_sets_the_truck_down_closer_than_200_ft_back_along_the_course() {
        let mut s = rescue_session();
        s.world.course = vec![CourseSegment::Straight(CourseStraight {
            ctype: 1, cspeed_type: 0, start: [0.0, 100.0, 0.0], end: [0.0, 100.0, 1000.0],
            dec_point: 0.0, speed: 0.0, speed_limit: 0.0, track_width: 0.0, last_entry: false,
        })];
        s.trucks[0].state.pos = [0.0, 108.0, 600.0];
        assert_eq!(s.helicopter_drop(), Some([0.0, 100.0, 400.0]));
    }

    #[test]
    fn hull_clears_nearby_obstacles_without_vertical_legs() {
        let s = rescue_session();
        let mut flight = create_flight(&s.trucks[0].state, [700.0, 100.0, 500.0], 0.0, false);
        let corridor = RescueCorridor::new(flight.path.start, flight.path.drop, 11.0, 8192.0);
        let mut points = Vec::new();
        for x in [520.0, 680.0] {
            let wall = create_box(&[x, 150.0, 500.0], &[2.0, 100.0, 40.0], 0.0, &[0.0; 3]);
            corridor.include(&wall, &mut points);
        }
        flight.path.fit(points);
        let path = flight.path;
        let vertices: Vec<_> = path.vertices().collect();
        assert_eq!(vertices.len(), 4);
        assert!(vertices.windows(2).all(|w| w[1][0] > w[0][0]));
        assert_eq!(vertices[1], [508.0, 211.0, 500.0]);
        assert_eq!(vertices[2], [692.0, 211.0, 500.0]);
    }

    #[test]
    fn upper_hull_keeps_only_supporting_corners_in_route_order() {
        let s = rescue_session();
        let mut path = create_flight(&s.trucks[0].state, [700.0, 100.0, 500.0], 0.0, false).path;
        path.fit(vec![[0.75, 150.0], [0.25, 125.0], [0.5, 130.0], [0.25, 170.0], [0.5, 160.0]]);
        assert_eq!(path.vertices().collect::<Vec<_>>(), [
            [500.0, 110.0, 500.0], [550.0, 170.0, 500.0], [650.0, 150.0, 500.0], [700.0, 108.0, 500.0],
        ]);
    }

    #[test]
    fn ground_box_and_rotated_model_across_the_seam() {
        let mut lo = vec![0u16; 256 * 256];
        let mut hi = lo.clone();
        lo[0] = 10;
        hi[0] = 20;
        let mut boxes = Vec::new();
        ground_boxes_around(&lo, &hi, 2.0, 16.0, &mut boxes, 2.0, 256, 0.0).unwrap();
        let mut drop = [2.0, 0.0, 16.0];
        for b in &boxes {
            raise_heli_drop(&mut drop, b, 8192.0);
        }
        assert_eq!(drop[1], 40.0);
        let deck = create_box(&[8190.0, 50.0, 16.0], &[4.0, 8.0, 30.0], 0.0, &[0.0, 0.0, std::f64::consts::FRAC_PI_2]);
        raise_heli_drop(&mut drop, &deck, 8192.0);
        assert_eq!(drop[1], 54.0);
        let mut beside = [2.0, 40.0, 20.0];
        raise_heli_drop(&mut beside, &deck, 8192.0);
        assert_eq!(beside[1], 40.0);
    }
}
