//! What the race session reads of a track build: OpenMTM2 `src/worker/track-build.js` `buildTrackRender`'s `sim`
//! object, the build's ground (`src/shared/build-terrain.js` `simGroundOfBuild`) and its truck models' figures.
//! Plain data, game feet; `crate::session::session_init` turns it into the session's init.

use crate::render_data::Bounds;
use crate::truck::TruckSim;
use openphotex::model::bin::BinPhysics;
use openphotex_sim::mtm2::world::checkpoints::Mtm2Checkpoint;
use serde_json::Value;
use std::collections::BTreeMap;

/// A course straight as the session takes it (`courseOf`).
#[derive(Clone, Debug, PartialEq)]
pub struct Straight {
    pub start_ft: [f64; 3],
    pub end_ft: [f64; 3],
    pub ctype: f64,
    pub cspeed_type: f64,
    pub cdec_point: f64,
    pub cspeed: f64,
    pub speed_limit: f64,
    pub track_width_ft: f64,
}

/// Convert a SIT box or ramp from file order to the local axes used by create_level_box
/// and create_ramp. Model bounds already use XYZ.
pub fn sit_size_xyz([length, width, height]: [f64; 3]) -> [f64; 3] {
    [width, height, length]
}

/// A solid level box (MTM2_PHYSICS.md 14.15), sized by its model's bounds when it has one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CollisionBox {
    pub position_ft: [f64; 3],
    pub theta: f64,
    pub phi: f64,
    pub psi: f64,
    /// Length, width, height as written (None where the SIT gives none).
    pub size_ft: Option<[f64; 3]>,
    pub mass: f64,
    pub box_type: f64,
    pub priority: f64,
    pub bounds: Option<Bounds>,
    pub sit_index: usize,
    pub bvel: Option<[f64; 3]>,
    pub hit_sound: Option<String>,
    pub model_name: String,
    /// The model's MPHY record, for a box with mass.
    pub physics: Option<BinPhysics>,
    /// A vehicle that crushes by its model's record (Community Patch 4 beta 0.56's MCRU): its number among the
    /// simulation's crush cars, and the height its hard part has when crushed, model feet.
    pub crush: Option<(usize, f64)>,
    /// An MTM1 checkpoint banner's pole.
    pub checkpoint_pole: bool,
    /// 4x4 Evolution: the model's origin in the box's frame, a ghost (moved but not met), the path that moves it, and
    /// where it hangs from that path's object (`{ pos, matrix }`).
    pub draw_offset: Option<[f64; 3]>,
    pub ghost: Option<bool>,
    pub path_root: Option<usize>,
    pub attach: Option<([f64; 3], [f64; 9])>,
}

/// A ramp (MTM2_PHYSICS.md 14.19).
#[derive(Clone, Debug, PartialEq)]
pub struct Ramp {
    pub position_ft: [f64; 3],
    pub theta: f64,
    pub phi: f64,
    pub psi: f64,
    pub size_ft: Option<[f64; 3]>,
    pub mass: f64,
    /// CP4 beta 0.55's modern ramp: front, centre and rear, percent.
    pub modern_ramp: Option<[f64; 3]>,
    pub bounds: Option<Bounds>,
}

/// A top-crush car (MTM2_PHYSICS.md 14.27): the SIT's record as JSON (OpenPhotex `SitTopCrush`) and its models' bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct TopCrush {
    pub car: Value,
    pub body_bounds: Option<Bounds>,
    pub cab_bounds: Option<Bounds>,
}

/// A model's collision triangles and their surface types (`collisionSoups`).
#[derive(Clone, Debug, PartialEq)]
pub struct Soup {
    pub positions: Vec<f32>,
    pub surface_types: Option<Vec<i16>>,
}

/// Triangles over the terrain with a surface value each (CPR's road, 4x4 Evolution's rocks and decks).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SurfaceTriangles {
    pub positions: Vec<f32>,
    pub surface_values: Vec<i32>,
}

/// A static wall (CPR's walls, 4x4 Evolution's objects and trees, CP4's tree trunks).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wall {
    pub pos: [f64; 3],
    pub size: [f64; 3],
    pub psi: f64,
    pub matrix: Option<[f64; 9]>,
    /// A 4x4 Evolution tree's id, and where it stands.
    pub tree: Option<String>,
    pub foot: Option<[f64; 3]>,
    pub cp4_tree: bool,
}

/// A point of CPR's centreline.
#[derive(Clone, Debug, PartialEq)]
pub struct CprLinePoint {
    pub pos: [f64; 3],
    pub left: f64,
    pub right: f64,
}

/// A start slot.
#[derive(Clone, Debug, PartialEq)]
pub struct GridSlot {
    /// The truck the SIT names there ("" where none).
    pub file: String,
    pub pos: [f64; 3],
    pub heading: f64,
}

/// Community Patch 4's lakes: a tile's lake id, and each lake's level.
#[derive(Clone, Debug, PartialEq)]
pub struct Lakes {
    pub tile_map: Vec<u8>,
    pub level_ft: Vec<f32>,
    pub cells: usize,
    /// For drawing: each kept body's id, level, whether it reflects, and its box in tiles `[min x, min z, max x, max z]`.
    pub bodies: Vec<(u8, f64, bool, [u16; 4])>,
}

/// Everything the session reads of a track.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TrackSim {
    // The ground (`simGroundOfBuild`).
    pub heights: Option<Vec<u8>>,
    pub heights_ft: Option<Vec<f32>>,
    pub fine_ft: Option<Vec<f32>>,
    pub lakes: Option<Lakes>,
    pub world_cells: usize,
    pub water_level_ft: Option<f64>,
    // The surface map.
    pub clr: Vec<u16>,
    pub texture_values: Vec<i32>,
    pub dirt_everywhere: bool,
    // Ground boxes: bytes a layer; `ground_box_v6` the version 6 depth, step and base (None: MTM's).
    pub ra0: Option<Vec<u8>>,
    pub ra1: Option<Vec<u8>>,
    pub cl0: Option<Vec<u8>>,
    pub ground_box_v6: Option<(u8, f64, f64)>,
    /// Feet a ground box step on a level whose step is not MTM's 2 ft (a Terminal Velocity or Fury3 level's 1 ft,
    /// Hellbender's 2: track-build.js `groundBoxStepFt` without `groundBoxDepth`), the simulation's alone.
    pub ground_box_step_ft: Option<f64>,
    pub boxes: Vec<CollisionBox>,
    pub collision_soups: BTreeMap<String, Soup>,
    /// Each animated collision model's key frames as soups and its frame time (16.16 s), for the CommPatch4 physics'
    /// keyframed shapes (Community Patch 4 beta 0.54 hotfix 2; track-build.js `keyframedSoups`).
    pub keyframed_soups: BTreeMap<String, crate::model::KeyframedSoup>,
    pub cp4_track: bool,
    pub top_crush: Vec<TopCrush>,
    pub ramps: Vec<Ramp>,
    pub course: Vec<Straight>,
    pub pro_course: Option<Vec<Straight>>,
    pub race_course: Option<Vec<Straight>>,
    pub pro_race_course: Option<Vec<Straight>>,
    pub route_courses: Vec<Option<Vec<Straight>>>,
    pub sonic_track: bool,
    pub start_on_nearest_segment: bool,
    pub road: Option<SurfaceTriangles>,
    pub walls: Option<Vec<Wall>>,
    pub cpr_line: Option<Vec<CprLinePoint>>,
    pub grid: Vec<GridSlot>,
    pub checkpoints: Vec<Mtm2Checkpoint>,
    /// 4x4 Evolution: object paths (`{ path, number, sitIndex, bottom }`, the path as OpenPhotex serializes it), the
    /// track script (`{ rules, triggers }`), the AI line (`{ points, speeds }`), rocks and decks, rock faces.
    pub paths: Vec<Value>,
    pub script: Option<Value>,
    pub evo_line: Option<Value>,
    /// A 4x4 Evolution world (`evoWorld`, worker/evo-track-build.js, 0.8.0): its trains ride the solid boxes under
    /// them, its bridges' decks, as well as the ground (docs/OPENMTM2_BUGS.md, "FM109's train").
    pub evo_world: bool,
    pub mesh_ground: Option<SurfaceTriangles>,
    pub faces: Option<Vec<f32>>,
    pub course_open: bool,
    /// The truck models built, in the order the JS keeps them (the SIT's grid trucks, then the race's).
    pub truck_models: Vec<(String, Option<TruckSim>)>,
}

impl TrackSim {
    /// A built truck's figures by id.
    pub fn truck(&self, id: &str) -> Option<&TruckSim> {
        self.truck_models.iter().find(|(k, _)| k == id).and_then(|(_, t)| t.as_ref())
    }
}
