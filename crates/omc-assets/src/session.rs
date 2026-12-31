//! The race session's init from a track build. Ports the assembly in OpenMTM2 `src/ui/screens/race.js` (around its
//! line 849; `tools/sim-traces.mjs` `sessionInit` records the same shape), `simGroundOfBuild` of
//! `src/shared/build-terrain.js` and `resolveAiBehaviour` of `src/app/settings.js`.
//!
//! The init is assembled as the JS object (JSON, camelCase) and read into `omc_sim::SessionInit` by the same
//! deserializer the recorded fixtures use, so the two cannot drift apart. The large typed arrays (heights, the surface
//! map, ground-box layers, road and mesh triangles, collision soups) bypass JSON: they are moved into the init
//! afterwards.

use crate::render_data::Bounds;
use crate::sim_data::*;
use crate::track::TrackBuild;
use crate::truck::TruckSim;
use omc_sim::SessionInit;
use openphotex_sim::mtm2::world::checkpoints::{CheckpointBox, Mtm2Checkpoint};
use serde_json::{json, Map, Value};

/// The race's choices besides the physics and the difficulty, at the values `tools/sim-traces.mjs` records.
#[derive(Clone, Debug)]
pub struct InitOptions {
    /// The grid's vehicles, slot i driving `vehicles[i % n]` (another game's track); `None`: each slot the truck the
    /// SIT names there.
    pub vehicles: Option<Vec<String>>,
    /// What a slot drives when its truck was not built.
    pub fallback_truck: String,
    pub weather: i32,
    pub laps: f64,
    /// "circuit", "summit", "drag".
    pub mode: String,
    /// Advanced, Computer trucks: "physics" (as the physics model), or a behaviour's name.
    pub ai_behaviour: String,
    /// The computer drivers drive every truck (the reference races).
    pub autopilot: bool,
    pub opponent_fps: f64,
    pub ai_speed: f64,
    pub cpr_skill: String,
}

impl Default for InitOptions {
    fn default() -> Self {
        Self {
            vehicles: None,
            fallback_truck: "BIGFOOT.TRK".into(),
            weather: 0,
            laps: 99.0,
            mode: "circuit".into(),
            ai_behaviour: "physics".into(),
            autopilot: true,
            opponent_fps: 30.0,
            ai_speed: 100.0,
            cpr_skill: "rookie".into(),
        }
    }
}

/// How the computer trucks drive (`resolveAiBehaviour`).
pub fn resolve_ai_behaviour(setting: &str, physics: &str) -> String {
    if setting == "physics" {
        return match physics {
            "omtm2" => "omtm2",
            "mtm1" => "mtm1",
            "mtm2" | "cp4" | "cpr" => "mtm2",
            "evo1" | "evo2" => "evo",
            _ => "omtm2",
        }
        .into();
    }
    if ["omtm2", "mtm2", "mtm1", "evo"].contains(&setting) { setting.into() } else { "omtm2".into() }
}

fn bounds(b: &Option<Bounds>) -> Value {
    b.map_or(Value::Null, |b| json!({ "min": b.min, "max": b.max }))
}

fn straight(s: &Straight) -> Value {
    json!({
        "startFt": s.start_ft, "endFt": s.end_ft, "ctype": s.ctype, "cspeedType": s.cspeed_type, "cdecPoint": s.cdec_point,
        "cspeed": s.cspeed, "speedLimit": s.speed_limit, "trackWidthFt": s.track_width_ft,
    })
}

fn course(c: &[Straight]) -> Value {
    Value::Array(c.iter().map(straight).collect())
}

fn check_box(b: &CheckpointBox) -> Value {
    json!({ "position": b.position, "angles": b.angles, "size": b.size, "matrix": b.matrix, "radius": b.radius })
}

fn checkpoint(c: &Mtm2Checkpoint) -> Value {
    json!({ "index": c.index, "gate": check_box(&c.gate), "detector": check_box(&c.detector) })
}

fn collision_box(b: &CollisionBox) -> Value {
    let mut o = json!({
        "positionFt": b.position_ft, "theta": b.theta, "phi": b.phi, "psi": b.psi, "sizeFt": b.size_ft, "mass": b.mass,
        "type": b.box_type, "priority": b.priority, "bounds": bounds(&b.bounds), "sitIndex": b.sit_index, "bvel": b.bvel,
        "hitSound": b.hit_sound, "modelName": b.model_name,
    });
    let m = o.as_object_mut().unwrap();
    if let Some(p) = b.physics {
        m.insert("physics".into(), json!(p));
    }
    if let Some((car, sink)) = b.crush {
        m.insert("crush".into(), json!({ "car": car, "sinkFt": sink }));
    }
    if b.checkpoint_pole {
        m.insert("checkpointPole".into(), true.into());
    }
    if let Some(d) = b.draw_offset {
        m.insert("drawOffset".into(), json!(d));
    }
    if let Some(g) = b.ghost {
        m.insert("ghost".into(), g.into());
    }
    if let Some(r) = b.path_root {
        m.insert("pathRoot".into(), r.into());
    }
    if let Some((pos, matrix)) = &b.attach {
        m.insert("attach".into(), json!({ "pos": pos, "matrix": matrix }));
    }
    o
}

fn wall(w: &Wall) -> Value {
    let mut o = json!({ "pos": w.pos, "size": w.size, "psi": w.psi });
    let m = o.as_object_mut().unwrap();
    if let Some(mx) = w.matrix {
        m.insert("matrix".into(), json!(mx));
    }
    if let Some(t) = &w.tree {
        m.insert("tree".into(), t.clone().into());
        if let Some(f) = w.foot {
            m.insert("foot".into(), json!(f));
        }
    }
    if w.cp4_tree {
        m.insert("cp4Tree".into(), true.into());
    }
    o
}

fn truck(t: &TruckSim) -> Value {
    let anchors = if t.anchors.iter().all(Option::is_some) { json!(t.anchors) } else { Value::Null };
    let mut o = json!({
        "anchors": anchors, "scrapePoints": t.scrape_points,
        "tire": t.tire.map(|t| json!({ "radiusFt": t.radius_ft, "widthFt": t.width_ft })),
        "evo": t.evo_spec.as_ref().map(|s| serde_json::to_value(s).unwrap_or_default()),
        "cpr": t.game.as_deref() == Some("CPR"), "restHubs": t.rest_hubs,
    });
    if !t.parts.is_empty() {
        o["parts"] = json!(t.parts);
    }
    o
}

/// The init's typed arrays, kept out of the JSON.
#[derive(Default)]
pub struct Heavy {
    pub heights: Option<Vec<u8>>,
    pub heights_ft: Option<Vec<f32>>,
    pub fine_ft: Option<Vec<f32>>,
    pub lakes: Option<(Vec<u8>, Vec<f32>)>,
    pub clr: Vec<u16>,
    pub ra0: Option<Vec<u8>>,
    pub ra1: Option<Vec<u8>>,
    pub cl0: Option<Vec<u8>>,
    pub road: Option<SurfaceTriangles>,
    pub mesh_ground: Option<SurfaceTriangles>,
    pub faces: Option<Vec<f32>>,
    pub soups: Vec<(String, Soup)>,
    pub keyframed: Vec<(String, crate::model::KeyframedSoup)>,
}

/// The init as the JS object without its typed arrays (left as empty or null), and those arrays.
pub fn init_parts(build: &TrackBuild, rules: &str, difficulty: i32, o: &InitOptions) -> (Value, Heavy) {
    let sim = &build.sim;
    // The course the trucks race, and which of `route_courses` it is (the JS filters that one out by identity).
    let pro = if difficulty == 2 { sim.pro_race_course.as_ref().map(|c| (c, Some(2))) } else { None };
    let (race_course, race_index) = pro
        .or_else(|| sim.race_course.as_ref().map(|c| (c, Some(1))))
        .unwrap_or((&sim.course, None));
    let route_courses: Vec<Value> = sim
        .route_courses
        .iter()
        .enumerate()
        .filter(|(i, c)| c.is_some() && Some(*i) != race_index)
        .map(|(_, c)| course(c.as_ref().unwrap()))
        .collect();
    let cp4_track_triangles = sim.cp4_track && rules == "omtm2";
    // Any other track under the OpenMTM2 physics: its surface models (props with a .SRF) collide by their triangles, so
    // a loop built of them is driven (race.js `surfaceTriangles`, OpenMTM2's rule; CP4 beta 0.54 hotfix 4).
    let surface_triangles = !sim.cp4_track && rules == "omtm2";
    let soups_on = rules == "cp4" || cp4_track_triangles || surface_triangles;
    let fallback = sim.truck(&o.fallback_truck).or_else(|| sim.truck_models.iter().find_map(|(_, t)| t.as_ref()));
    let trucks: Vec<Value> = sim
        .grid
        .iter()
        .enumerate()
        .map(|(slot, g)| {
            let model = match &o.vehicles {
                Some(v) if !v.is_empty() => sim.truck(&v[slot % v.len()]),
                _ => sim.truck(&g.file),
            }
            .or(fallback);
            json!({
                "truck": model.map_or(json!({}), truck),
                "start": { "pos": g.pos, "heading": g.heading },
                "autopilot": o.autopilot, "remote": false, "remoteComputer": false, "lane": slot,
            })
        })
        .collect();
    let checkpoints: Vec<Value> = sim.checkpoints.iter().map(checkpoint).collect();
    let (step, depth, base) = match sim.ground_box_v6 {
        Some((d, s, b)) => (json!(s), d as f64, b),
        None => (sim.ground_box_step_ft.map_or(Value::Null, |s| json!(s)), 8.0, 0.0),
    };
    let surface = |t: &Option<SurfaceTriangles>| t.as_ref().map(|_| json!({ "positions": [], "surfaceValues": [] }));
    let mut init = json!({
        "heights": Value::Null, "heightsFt": Value::Null, "fineFt": Value::Null,
        "lakes": sim.lakes.as_ref().map(|_| json!({ "tileMap": [], "levelFt": [] })),
        "road": surface(&sim.road),
        "walls": sim.walls.as_ref().map(|w| w.iter().map(wall).collect::<Vec<_>>()),
        "cprLine": sim.cpr_line.as_ref().map(|l| l.iter().map(|p| json!({ "pos": p.pos, "left": p.left, "right": p.right })).collect::<Vec<_>>()),
        "meshGround": surface(&sim.mesh_ground),
        "faces": Value::Null,
        "worldCells": sim.world_cells,
        "startOnNearestSegment": sim.start_on_nearest_segment,
        "opponentFps": o.opponent_fps, "looseWheels": false, "aiSpeed": o.ai_speed, "cprSkill": o.cpr_skill,
        "clr": [], "textureValues": sim.texture_values,
        "dirtEverywhere": sim.dirt_everywhere,
        "groundBoxStepFt": step, "groundBoxDepth": depth, "groundBoxBaseFt": base,
        "ra0": Value::Null, "ra1": Value::Null, "cl0": Value::Null,
        "boxes": sim.boxes.iter().map(collision_box).collect::<Vec<_>>(),
        "paths": sim.paths, "script": sim.script,
        "ramps": sim.ramps.iter().map(|r| json!({
            "positionFt": r.position_ft, "theta": r.theta, "phi": r.phi, "psi": r.psi, "sizeFt": r.size_ft, "mass": r.mass,
            "modernRamp": r.modern_ramp, "bounds": bounds(&r.bounds),
        })).collect::<Vec<_>>(),
        "topCrush": sim.top_crush.iter().map(|t| {
            let mut v = t.car.clone();
            if let Some(m) = v.as_object_mut() {
                m.insert("bodyBounds".into(), bounds(&t.body_bounds));
                m.insert("cabBounds".into(), bounds(&t.cab_bounds));
            }
            v
        }).collect::<Vec<_>>(),
        "course": course(race_course),
        "routeCourses": route_courses,
        "sonicTrack": sim.sonic_track,
        "waterLevelFt": sim.water_level_ft,
        "weather": o.weather, "rules": rules,
        "cp4Collision": "triangles", "cp4SubstepsOffline": false,
        "collisionSoups": if soups_on {
            Value::Object(sim.collision_soups.keys().map(|k| (k.clone(), json!({ "positions": [], "surfaceTypes": Value::Null }))).collect::<Map<_, _>>())
        } else { Value::Null },
        // CP4 beta 0.54 hotfix 2's keyframed shapes: the CommPatch4 physics only (and CP4 collisions, which the session
        // checks by its rules' collision mode).
        "keyframedSoups": if rules == "cp4" {
            Value::Object(sim.keyframed_soups.keys().map(|k| (k.clone(), json!({}))).collect::<Map<_, _>>())
        } else { Value::Null },
        // A track format version 6 (.SI3) world: Community Patch 4's computer drag trucks keep its classic drag AI there.
        "v6World": sim.ground_box_v6.is_some(),
        "cp4TrackTriangles": cp4_track_triangles, "surfaceTriangles": surface_triangles, "difficulty": difficulty, "autoShift": true, "shiftInAuto": true,
        "checkpointHeli": false, "aiBehaviour": resolve_ai_behaviour(&o.ai_behaviour, rules), "evoLine": sim.evo_line,
        "steeringResponse": 10, "steerCurveMode": 0, "steerRange": 90, "steerExpo": 100, "steerSpeedSens": 35,
        "trucks": trucks,
        "checkpointGates": checkpoints,
        "race": { "checkpoints": checkpoints, "laps": o.laps, "mode": o.mode },
        "extension": Value::Null, "net": Value::Null,
    });
    // The JS leaves the ground-box fields out of `sim` where they are MTM's own.
    let _ = init.as_object_mut();
    // `evoWorld` is the 4x4 Evolution build's alone (worker/evo-track-build.js): absent elsewhere.
    if sim.evo_world {
        if let Some(m) = init.as_object_mut() {
            m.insert("evoWorld".into(), true.into());
        }
    }
    let heavy = Heavy {
        heights: sim.heights.clone(),
        heights_ft: sim.heights_ft.clone(),
        fine_ft: sim.fine_ft.clone(),
        lakes: sim.lakes.as_ref().map(|l| (l.tile_map.clone(), l.level_ft.clone())),
        clr: sim.clr.clone(),
        ra0: sim.ra0.clone(),
        ra1: sim.ra1.clone(),
        cl0: sim.cl0.clone(),
        road: sim.road.clone(),
        mesh_ground: sim.mesh_ground.clone(),
        faces: sim.faces.clone(),
        soups: if soups_on { sim.collision_soups.iter().map(|(k, v)| (k.clone(), v.clone())).collect() } else { Vec::new() },
        keyframed: if rules == "cp4" { sim.keyframed_soups.iter().map(|(k, v)| (k.clone(), v.clone())).collect() } else { Vec::new() },
    };
    (init, heavy)
}

/// Whole floats as JSON integers: the init's integer fields (a box's `type`, a slot's `lane`) take no `9.0`, as a
/// JavaScript number would be written `9`; a float field reads an integer as well.
fn whole_numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15 && !n.is_i64() && !n.is_u64()) {
                *v = Value::from(f as i64);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(whole_numbers),
        Value::Object(o) => o.values_mut().for_each(whole_numbers),
        _ => {}
    }
}

/// The session's init for a race on a built track (`sessionInit`): `rules` the physics model ("omtm2", "mtm2",
/// "mtm1", "cp4", "evo1", "evo2", "cpr"), `difficulty` 0..2.
pub fn session_init(build: &TrackBuild, rules: &str, difficulty: i32, o: &InitOptions) -> Result<SessionInit, String> {
    let (mut light, heavy) = init_parts(build, rules, difficulty, o);
    whole_numbers(&mut light);
    let mut init: SessionInit = serde_json::from_value(light).map_err(|e| format!("session init: {e}"))?;
    init.heights = heavy.heights;
    init.heights_ft = heavy.heights_ft;
    init.fine_ft = heavy.fine_ft;
    if let (Some(l), Some((tile_map, level_ft))) = (init.lakes.as_mut(), heavy.lakes) {
        l.tile_map = tile_map;
        l.level_ft = level_ft;
    }
    init.clr = Some(heavy.clr);
    init.ra0 = heavy.ra0;
    init.ra1 = heavy.ra1;
    init.cl0 = heavy.cl0;
    if let (Some(r), Some(t)) = (init.road.as_mut(), heavy.road) {
        r.positions = t.positions;
        r.surface_values = t.surface_values;
    }
    if let (Some(r), Some(t)) = (init.mesh_ground.as_mut(), heavy.mesh_ground) {
        r.positions = t.positions;
        r.surface_values = t.surface_values;
    }
    init.faces = heavy.faces;
    if let Some(soups) = init.collision_soups.as_mut() {
        for (k, s) in heavy.soups {
            if let Some(slot) = soups.get_mut(&k) {
                slot.positions = s.positions;
                slot.surface_types = s.surface_types;
            }
        }
    }
    if let Some(soups) = init.keyframed_soups.as_mut() {
        for (k, s) in heavy.keyframed {
            if let Some(slot) = soups.get_mut(&k) {
                slot.frames = s.frames;
                slot.frame_ticks = s.frame_ticks;
            }
        }
    }
    Ok(init)
}
