//! The session's init payload (not a port of one JS file): what OpenMTM2's `src/ui/screens/race.js` builds for
//! `createSession` (around its line 849; `tools/sim-traces.mjs` `sessionInit` records the same shape). In the app the
//! Rust track build fills it in process; the recorded fixtures carry the same fields as JSON, their typed arrays as
//! `{ $typed, base64 }` (read only with the `fixtures` feature).
//!
//! The extensions' payload is kept as the JSON it is (`crate::extensions` reads it).

use crate::evo_paths::EvoPath;
use openphotex_sim::cpr::CprSetupInput;
use openphotex_sim::evo::{EvoGarage, EvoVehicleSpec};
use openphotex_sim::mtm2::{
    LevelBoxSource, ModelBounds, Mtm2Checkpoint, Mtm2TruckSetup, RampSource, SitStraightInput, TopCrushSource, TruckSpecInput,
};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Typed arrays: a JSON list of numbers, or (with the `fixtures` feature) a recorded `{ $typed, base64 }` whose bytes
/// are the array's, little endian (an ArrayBuffer's bytes are read as the field's element type).
pub mod typed {
    use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
    use serde::Deserialize;
    use std::fmt;
    use std::marker::PhantomData;

    /// An element type a typed array carries.
    pub trait Elem: Sized + for<'de> Deserialize<'de> {
        const SIZE: usize;
        fn from_le(b: &[u8]) -> Self;
    }
    macro_rules! elem {
        ($($t:ty),*) => {$(
            impl Elem for $t {
                const SIZE: usize = std::mem::size_of::<$t>();
                fn from_le(b: &[u8]) -> Self {
                    <$t>::from_le_bytes(b.try_into().expect("a whole element"))
                }
            }
        )*};
    }
    elem!(u8, i8, u16, i16, u32, i32, f32, f64);

    struct V<T>(PhantomData<T>);

    impl<'de, T: Elem> Visitor<'de> for V<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a list of numbers or a recorded typed array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
            while let Some(v) = seq.next_element()? {
                out.push(v);
            }
            Ok(out)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Vec<T>, A::Error> {
            let mut b64: Option<String> = None;
            while let Some(key) = map.next_key::<String>()? {
                if key == "base64" {
                    b64 = Some(map.next_value()?);
                } else {
                    map.next_value::<de::IgnoredAny>()?;
                }
            }
            let b64 = b64.ok_or_else(|| de::Error::missing_field("base64"))?;
            let bytes = decode(&b64).map_err(de::Error::custom)?;
            if bytes.len() % T::SIZE != 0 {
                return Err(de::Error::custom("a typed array of a part element"));
            }
            Ok(bytes.chunks_exact(T::SIZE).map(T::from_le).collect())
        }
    }

    #[cfg(feature = "fixtures")]
    fn decode(s: &str) -> Result<Vec<u8>, String> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(s).map_err(|e| e.to_string())
    }
    #[cfg(not(feature = "fixtures"))]
    fn decode(_: &str) -> Result<Vec<u8>, String> {
        Err("a recorded typed array needs omc-sim's `fixtures` feature".into())
    }

    struct Opt<T>(PhantomData<T>);

    impl<'de, T: Elem> Visitor<'de> for Opt<T> {
        type Value = Option<Vec<T>>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("null, a list of numbers or a recorded typed array")
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
            d.deserialize_any(V(PhantomData)).map(Some)
        }
    }

    /// `deserialize_with` for an optional typed array.
    pub fn opt<'de, D: Deserializer<'de>, T: Elem>(d: D) -> Result<Option<Vec<T>>, D::Error> {
        d.deserialize_option(Opt(PhantomData))
    }
    /// `deserialize_with` for a typed array.
    pub fn vec<'de, D: Deserializer<'de>, T: Elem>(d: D) -> Result<Vec<T>, D::Error> {
        d.deserialize_any(V(PhantomData))
    }
}

/// Community Patch 4's lakes: per 32 ft tile, the lake id, and each lake's surface in feet.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LakesInit {
    #[serde(deserialize_with = "typed::vec")]
    pub tile_map: Vec<u8>,
    #[serde(deserialize_with = "typed::vec")]
    pub level_ft: Vec<f32>,
}

/// A 4x4 Evolution tree's id: the track build names them `t<n>`; the JS tests it for truth (`if (w.tree)`), so an
/// empty name or a 0 is no tree.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum TreeId {
    Name(String),
    Number(f64),
}

impl TreeId {
    /// JavaScript's truth of the id.
    pub fn truthy(&self) -> bool {
        match self {
            TreeId::Name(s) => !s.is_empty(),
            TreeId::Number(n) => *n != 0.0 && !n.is_nan(),
        }
    }
}

/// A static wall (CPR's walls, 4x4 Evolution's objects and trees, CP4's tree trunks).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallInit {
    pub pos: [f64; 3],
    pub size: [f64; 3],
    #[serde(default)]
    pub psi: f64,
    #[serde(default)]
    pub matrix: Option<[f64; 9]>,
    /// A 4x4 Evolution tree's trunk (its id): solid, and leaned when touched, about its `foot`.
    #[serde(default)]
    pub tree: Option<TreeId>,
    #[serde(default)]
    pub foot: Option<[f64; 3]>,
    /// A Community Patch 4 tree trunk.
    #[serde(default)]
    pub cp4_tree: bool,
}

/// `BoxInit::crush`: its number among the crush cars, and the height its hard part has when crushed, model feet.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordCrushInit {
    pub car: usize,
    pub sink_ft: f64,
}

/// A level box: its SIT record and what the track build adds.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxInit {
    #[serde(flatten)]
    pub src: LevelBoxSource,
    /// A vehicle that crushes by its model's record (Community Patch 4 beta 0.56's MCRU).
    #[serde(default)]
    pub crush: Option<RecordCrushInit>,
    #[serde(default)]
    pub bounds: Option<ModelBounds>,
    #[serde(default)]
    pub sit_index: Option<i64>,
    /// A moving object's SIT velocity (MTM2_PHYSICS.md 14.18).
    #[serde(default)]
    pub bvel: Option<[f64; 3]>,
    #[serde(default)]
    pub model_name: Option<String>,
    #[serde(default)]
    pub checkpoint_pole: bool,
    /// A 4x4 Evolution object's model origin in the box's frame.
    #[serde(default)]
    pub draw_offset: Option<[f64; 3]>,
    /// Moved by a 4x4 Evolution object path (game/evo-paths.js): the sitIndex of the path's object.
    #[serde(default)]
    pub path_root: Option<i64>,
    /// What hangs from a path's object: its place in the object's frame.
    #[serde(default)]
    pub attach: Option<AttachInit>,
    /// Moved by its path but met by nothing (its class does not collide).
    #[serde(default)]
    pub ghost: bool,
}

/// A box hung from a path's object: its offset and turn in the object's frame (row-major).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct AttachInit {
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
}

/// A layer of triangles over the terrain (CPR's road, 4x4 Evolution's rocks and decks): nine numbers a triangle and
/// one surface value a triangle.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadInit {
    #[serde(deserialize_with = "typed::vec")]
    pub positions: Vec<f32>,
    #[serde(deserialize_with = "typed::vec")]
    pub surface_values: Vec<i32>,
}

/// A point of CPR's .TRK centreline (game/cpr-driver.js `createWidthLookup`).
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CprLineInit {
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    #[serde(default)]
    pub left: Option<f64>,
    #[serde(default)]
    pub right: Option<f64>,
}

/// 4x4 Evolution's recorded AI line: positions and each one's speed, ft/s.
#[derive(Debug, Clone, Deserialize)]
pub struct EvoLineInit {
    #[serde(default)]
    pub points: Vec<[f64; 3]>,
    #[serde(default)]
    pub speeds: Vec<Option<f64>>,
}

/// A 4x4 Evolution object path: the path, its object's sitIndex, its number for the script, its bottom.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathInit {
    pub path: EvoPath,
    pub sit_index: i64,
    #[serde(default)]
    pub number: Option<f64>,
    #[serde(default)]
    pub bottom: Option<f64>,
}

/// A script word: the parser gives strings; a number is read as its text.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum ScriptArg {
    Text(String),
    Number(f64),
}

impl ScriptArg {
    /// `String(arg)`.
    pub fn text(&self) -> String {
        match self {
            ScriptArg::Text(s) => s.clone(),
            ScriptArg::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 1e21 { format!("{}", *n as i64) } else { format!("{n}") }
            }
        }
    }
}

/// A call in the track script: `name(args)`.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptCall {
    pub name: String,
    #[serde(default)]
    pub args: Vec<ScriptArg>,
}

/// One condition of a rule: a call or a flag, perhaps negated.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptCondition {
    #[serde(default)]
    pub negate: bool,
    #[serde(default)]
    pub call: Option<ScriptCall>,
    #[serde(default)]
    pub flag: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScriptRule {
    #[serde(default)]
    pub conditions: Vec<ScriptCondition>,
    #[serde(default)]
    pub actions: Vec<ScriptCall>,
}

/// A trigger box the script names.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptTrigger {
    pub name: String,
    pub pos: [f64; 3],
    pub size: [f64; 3],
    #[serde(default)]
    pub orient: [f64; 3],
}

/// The track's script (OpenPhotex parseEvoScript): its rules, and the trigger boxes they name.
#[derive(Debug, Clone, Deserialize)]
pub struct ScriptInit {
    #[serde(default)]
    pub rules: Vec<ScriptRule>,
    #[serde(default)]
    pub triggers: Vec<ScriptTrigger>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RampInit {
    #[serde(flatten)]
    pub src: RampSource,
    #[serde(default)]
    pub bounds: Option<ModelBounds>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopCrushInit {
    #[serde(flatten)]
    pub src: TopCrushSource,
    #[serde(default)]
    pub body_bounds: Option<ModelBounds>,
    #[serde(default)]
    pub cab_bounds: Option<ModelBounds>,
}

/// A model's collision triangles (CP4's triangle collision).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoupInit {
    #[serde(deserialize_with = "typed::vec")]
    pub positions: Vec<f32>,
    #[serde(default, deserialize_with = "typed::opt")]
    pub surface_types: Option<Vec<i16>>,
}

/// An animated model's key frames as collision soups and the time one frame lasts, 16.16 s (Community Patch 4 beta
/// 0.54 hotfix 2's keyframed shapes, `keyframedSoups`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyframedSoupInit {
    /// Each frame's triangles, nine numbers each (typed arrays).
    #[serde(default, deserialize_with = "typed_frames")]
    pub frames: Vec<Vec<f32>>,
    #[serde(default)]
    pub frame_ticks: f64,
}

/// A list of typed arrays (`keyframedSoups[name].frames`).
fn typed_frames<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Vec<f32>>, D::Error> {
    struct Frame(Vec<f32>);
    impl<'de> Deserialize<'de> for Frame {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            typed::vec(d).map(Frame)
        }
    }
    Ok(Vec::<Frame>::deserialize(d)?.into_iter().map(|f| f.0).collect())
}

/// A truck's figures: MTM2's, and whether it is another game's vehicle.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruckModelInit {
    #[serde(flatten)]
    pub spec: TruckSpecInput,
    /// A 4x4 Evolution vehicle's own figures (worker/foreign-truck-build.js), for the Evo physics.
    #[serde(default)]
    pub evo: Option<EvoVehicleSpec>,
    /// A CART Precision Racing car, which the CPR physics drives on its own figures.
    #[serde(default)]
    pub cpr: bool,
    /// A destructible truck's parts (truck_parts.rs), none for any other.
    #[serde(default)]
    pub parts: Vec<crate::truck_parts::PartSpec>,
}

/// A 4x4 Evolution vehicle's Garage settings (`setup.evo`): the setters', and the tire tread.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct EvoSetupInit {
    #[serde(flatten)]
    pub garage: EvoGarage,
    #[serde(default)]
    pub tread: Option<f64>,
}

/// The Garage setup: MTM2's, and another game's vehicle's own (`evo`, `cpr`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct TruckSetupInit {
    #[serde(flatten)]
    pub mtm2: Mtm2TruckSetup,
    #[serde(default)]
    pub evo: Option<EvoSetupInit>,
    #[serde(default)]
    pub cpr: Option<CprSetupInput>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StartInit {
    pub pos: [f64; 3],
    #[serde(default)]
    pub heading: Option<f64>,
    /// A place an extension added behind the grid: where on the course it stands.
    #[serde(skip)]
    pub trail: Option<omc_rules::extensions::start_places::TrailSpot>,
}

/// One truck of the grid.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruckInit {
    pub truck: TruckModelInit,
    pub start: StartInit,
    #[serde(default)]
    pub autopilot: bool,
    #[serde(default)]
    pub remote: bool,
    #[serde(default)]
    pub remote_computer: bool,
    #[serde(default)]
    pub lane: Option<usize>,
    /// The Garage setup (the player's, or every truck's under CP4's rules).
    #[serde(default)]
    pub setup: Option<TruckSetupInit>,
    /// A drag weekend's computer driver: how deep it stages, and its launch after (or, negative, before) the green.
    #[serde(default)]
    pub stage_depth: Option<f64>,
    #[serde(default)]
    pub launch: Option<f64>,
}

/// The race.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RaceInit {
    #[serde(default)]
    pub checkpoints: Vec<Mtm2Checkpoint>,
    #[serde(default)]
    pub laps: Option<f64>,
    /// "circuit", "summit", "drag" (rally is a circuit).
    #[serde(default)]
    pub mode: Option<String>,
    /// Community Patch 4's race rules (game/cpx-rules.js), checked.
    #[serde(default)]
    pub race_rules: Option<crate::cpx_rules::CpxRules>,
    /// A drag strip's lane 1 course (the SIT's course 2).
    #[serde(default)]
    pub lane_course: Option<Vec<SitStraightInput>>,
    /// A .CPX race's courses, by number.
    #[serde(default)]
    pub cpx_courses: Option<Vec<Option<Vec<SitStraightInput>>>>,
    #[serde(default)]
    pub auto_stage: bool,
}

/// An online room.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetInit {
    /// "legacy", "smooth" or "cp4".
    #[serde(default)]
    pub policy: Option<String>,
    /// An extension race's role: "owner" or "follower".
    #[serde(default)]
    pub authority: Option<String>,
    /// A drag weekend's pass, one of several run at once in the room: each machine judges its own trucks' lanes.
    #[serde(default)]
    pub pass: bool,
}

/// Loose Wheels (Options, Game): off, or the mutator's payload (`{ mode: "loose-wheels", repairS }`,
/// game/extensions/loader.js `looseWheelsFor`). A flag is no payload (the JS's `createMutatorSession` reads `mode`).
#[derive(Debug, Clone, Default)]
pub struct LooseWheels(pub Option<serde_json::Value>);

impl<'de> Deserialize<'de> for LooseWheels {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(LooseWheels(v.is_object().then_some(v)))
    }
}

/// Community Patch 4 beta 0.55's race rules (race.js `cp4Rules055`, OpenMTM2 docs/CP4_EXE_ANALYSIS.md 24), each off
/// unless the race turns it on (Options, Advanced, CP4; the room's owner online).
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Cp4Rules055 {
    /// No helicopter in a drag race, for the player or the computer trucks.
    pub drag_no_heli: bool,
    /// A truck that crashes in a drag stays crashed: no reset, no stuck count, no helicopter.
    pub drag_stay_crashed: bool,
    /// Landing sideways in a drag race disqualifies.
    pub drag_sideways_dq: bool,
    /// The player's helicopter sets the truck down at the start of its course segment.
    pub heli_segment_start: bool,
    /// A computer truck lying over rights itself before it calls the helicopter.
    pub cpu_self_right: bool,
    /// From 1st, rolling forward, Neutral and Reverse only at 30 mph or slower.
    pub low_speed_neutral: bool,
}

/// The session's init payload.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInit {
    /// The world's side in 32 ft cells: 256, or a track format version 6 world's 512.
    #[serde(default)]
    pub world_cells: Option<usize>,
    /// MTM byte heights (2 ft steps), or corner heights in feet and a finer grid over them.
    #[serde(default, deserialize_with = "typed::opt")]
    pub heights: Option<Vec<u8>>,
    #[serde(default, deserialize_with = "typed::opt")]
    pub heights_ft: Option<Vec<f32>>,
    #[serde(default, deserialize_with = "typed::opt")]
    pub fine_ft: Option<Vec<f32>>,
    #[serde(default)]
    pub lakes: Option<LakesInit>,
    /// CART Precision Racing's road layer: the ground where it lies over the terrain.
    #[serde(default)]
    pub road: Option<RoadInit>,
    #[serde(default)]
    pub walls: Option<Vec<WallInit>>,
    /// CPR's centreline, whose widths its cars' computer drivers read (game/cpr-driver.js).
    #[serde(default)]
    pub cpr_line: Option<Vec<CprLineInit>>,
    /// 4x4 Evolution's surfaces over the terrain (rocks, decks): a truck's ground only where they are under it.
    #[serde(default)]
    pub mesh_ground: Option<RoadInit>,
    /// 4x4 Evolution's rock faces: 12 numbers each (three corners and an outward point).
    #[serde(default, deserialize_with = "typed::opt")]
    pub faces: Option<Vec<f32>>,
    #[serde(default)]
    pub start_on_nearest_segment: bool,
    #[serde(default)]
    pub opponent_fps: Option<f64>,
    #[serde(default)]
    pub loose_wheels: LooseWheels,
    /// The imported mutators the player has on, with their code, and what starts their `Math.random` (sim-worker.js
    /// `init`'s `mutators`).
    #[serde(skip)]
    pub mutators: Vec<omc_rules::extensions::mutators::RaceMutator>,
    #[serde(skip)]
    pub mutator_seed: u32,
    /// A mode's trucks at another size (Tiny trucks; crate::truck_scale): 1 unless told. Their figures stay full size.
    #[serde(default)]
    pub truck_scale: Option<f64>,
    /// Crash Damage as the race starts, for the destructible trucks' parts; on unless told.
    #[serde(default)]
    pub crash_damage: Option<bool>,
    #[serde(default)]
    pub ai_speed: Option<f64>,
    #[serde(default)]
    pub cpr_skill: Option<String>,
    /// The surface map's words and the texture values they index.
    #[serde(default, deserialize_with = "typed::opt")]
    pub clr: Option<Vec<u16>>,
    #[serde(default, deserialize_with = "typed::opt")]
    pub texture_values: Option<Vec<i32>>,
    #[serde(default)]
    pub dirt_everywhere: bool,
    #[serde(default)]
    pub ground_box_step_ft: Option<f64>,
    /// 8 (byte layers) or 16 (u16 layers, little endian in `ra0` / `ra1`).
    #[serde(default)]
    pub ground_box_depth: Option<u32>,
    #[serde(default)]
    pub ground_box_base_ft: Option<f64>,
    /// The ground-box layers' bytes.
    #[serde(default, deserialize_with = "typed::opt")]
    pub ra0: Option<Vec<u8>>,
    #[serde(default, deserialize_with = "typed::opt")]
    pub ra1: Option<Vec<u8>>,
    /// The ground boxes' face textures (`.CL0`): 6 bytes a cell (narrow) or 12 (six 2-byte words).
    #[serde(default, deserialize_with = "typed::opt")]
    pub cl0: Option<Vec<u8>>,
    #[serde(default)]
    pub boxes: Vec<BoxInit>,
    /// 4x4 Evolution 2's object paths and track script.
    #[serde(default)]
    pub paths: Vec<PathInit>,
    #[serde(default)]
    pub script: Option<ScriptInit>,
    #[serde(default)]
    pub ramps: Vec<RampInit>,
    #[serde(default)]
    pub top_crush: Vec<TopCrushInit>,
    #[serde(default)]
    pub course: Option<Vec<SitStraightInput>>,
    #[serde(default)]
    pub route_courses: Vec<Vec<SitStraightInput>>,
    #[serde(default)]
    pub sonic_track: bool,
    #[serde(default)]
    pub water_level_ft: Option<f64>,
    #[serde(default)]
    pub weather: Option<i32>,
    /// The physics model: "omtm2", "mtm2", "mtm1", "cp4", an Evo or a CPR model's name.
    #[serde(default)]
    pub rules: Option<String>,
    /// CP4's collision: "classic" boxes, else triangles.
    #[serde(default)]
    pub cp4_collision: Option<String>,
    /// Community Patch 4 beta 0.56's Accurate Hit Spin, under the OpenMTM2 and CommPatch4 physics.
    #[serde(default)]
    pub cp4_hit_spin: bool,
    #[serde(default)]
    pub cp4_substeps_offline: bool,
    #[serde(default)]
    pub collision_soups: Option<BTreeMap<String, SoupInit>>,
    /// CP4 beta 0.54 hotfix 2's keyframed shapes (docs/CP4_EXE_ANALYSIS.md 20): the CommPatch4 physics with CP4
    /// collisions only.
    #[serde(default)]
    pub keyframed_soups: Option<BTreeMap<String, KeyframedSoupInit>>,
    /// A track format version 6 (.SI3) world: Community Patch 4's computer drag trucks keep its classic drag AI there.
    #[serde(default)]
    pub v6_world: bool,
    #[serde(default)]
    pub cp4_track_triangles: bool,
    /// Any other track under the OpenMTM2 physics (race.js `surfaceTriangles`, OpenMTM2's rule): its surface models
    /// (static props with a .SRF) collide by their triangles, so a loop built of them is driven round (CP4 beta 0.54
    /// hotfix 4, docs/CP4_EXE_ANALYSIS.md 21.2).
    #[serde(default)]
    pub surface_triangles: bool,
    #[serde(default)]
    pub difficulty: Option<i32>,
    #[serde(default)]
    pub auto_shift: Option<bool>,
    #[serde(default)]
    pub shift_in_auto: bool,
    #[serde(default)]
    pub checkpoint_heli: bool,
    #[serde(default)]
    pub heli_response: omc_rules::settings::HeliResponse,
    #[serde(default, rename = "cp4Rules055")]
    pub cp4_rules_055: Cp4Rules055,
    /// How the computer trucks drive: "omtm2", "mtm2", "mtm1" or "evo".
    #[serde(default)]
    pub ai_behaviour: Option<String>,
    /// The track's AI line, which the EVO drivers follow (game/evo-driver.js).
    #[serde(default)]
    pub evo_line: Option<EvoLineInit>,
    /// A 4x4 Evolution world (`evoWorld`): its moving objects ride the solid boxes under them as well as the ground.
    #[serde(default)]
    pub evo_world: bool,
    #[serde(default)]
    pub steering_response: Option<f64>,
    #[serde(default)]
    pub steer_curve_mode: Option<i32>,
    #[serde(default)]
    pub steer_range: Option<f64>,
    #[serde(default)]
    pub steer_expo: Option<f64>,
    #[serde(default)]
    pub steer_speed_sens: Option<f64>,
    /// ai-lab tuning over the computer drivers (None: the game's own figures).
    #[serde(default)]
    pub ai_tuning: Option<crate::cpu_pace::AiTuning>,
    #[serde(default)]
    pub trucks: Vec<TruckInit>,
    #[serde(default)]
    pub checkpoint_gates: Option<Vec<Mtm2Checkpoint>>,
    #[serde(default)]
    pub race: Option<RaceInit>,
    /// An extension mode's payload (race-loader.js `prepare`'s `simulation`), as the JS's plain object.
    #[serde(default)]
    pub extension: Option<serde_json::Value>,
    #[serde(default)]
    pub net: Option<NetInit>,
}
