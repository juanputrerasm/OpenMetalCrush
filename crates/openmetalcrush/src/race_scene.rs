//! The race screen's side of what an extension mode draws, ported from OpenMTM2 `src/ui/screens/race.js`: the extension
//! scene made with the race (`createExtensionScene(scene, world, extensionDress, { looseWheels })`, its pipelines built
//! as the track loads), each frame the arrow over the mode's truck (`extensionMarkerTarget`, `updateMarker`: not from
//! inside that truck's cab), what the mode draws as it runs (`extensionScene.update`), and Time Attack's see-through
//! ghost (`ghostTruck`, `timeAttackFrame`: the ghost's pose for the lap time, at the copy nearest the player).
//!
//! Combat's and Deathmatch's state is the race's `extension` view; Wheels damage (a mutator beside any mode) draws as
//! Combat does from its own (`latest.wheels`: the session's `SimFrame::wheels`), the scene made with `loose_wheels`
//! whenever the session runs the mutator.

use omc_render::extensions::combat_scene::{CombatInput, DrawnPose, LooseTire, SparkTouch, TruckLook};
use omc_render::extensions::it_marker::MarkerCamera;
use omc_render::extensions::gpu::Needs;
use omc_render::extensions::ExtensionScene;
use omc_render::renderer::{CameraInput, Renderer, TruckDraw};
use omc_render::TruckPose;
use serde_json::Value;

/// A race's extension scene and what it hands the renderer and the effects this frame.
pub struct RaceScene {
    scene: ExtensionScene,
    pub looks: Vec<TruckLook>,
    pub loose: Vec<LooseTire>,
    pub sparks: Vec<SparkTouch>,
    pub ghost: Vec<TruckDraw>,
}

/// What a frame of the race gives the scene.
pub struct SceneFrame<'a> {
    /// The mode's state (`latest.race.extension`) and Loose Wheels' (`latest.wheels`).
    pub state: Option<&'a Value>,
    pub wheels: Option<&'a Value>,
    /// The trucks as drawn, the truck the camera is on, whether the view is the cab's.
    pub shown: &'a [TruckPose],
    pub target: usize,
    pub in_cab: bool,
    pub camera: &'a CameraInput,
    /// The camera's far plane, feet.
    pub far: f64,
    /// Seconds, for the arrow's bob; the step (0 while paused).
    pub time: f64,
    pub dt: f64,
    pub world_ft: f64,
    /// The ground a debris shard lands on (`tireFloor`).
    pub floor_at: &'a dyn Fn(f64, f64, f64) -> f64,
    /// The ghost trucks: each one's model and pose (Time Attack's best lap, Hall of Fame recordings, Mudroom ghosts).
    pub ghosts: &'a [(usize, omc_rules::extensions::time_attack::GhostFrame)],
    /// The crushed cars' bits and dust (`crushed_cars`), drawn with the mode's.
    pub extra: Option<&'a omc_render::extensions::gpu::ExtensionFrame>,
}

impl RaceScene {
    /// The scene for a race's mode (`dress`), built where the mode draws anything, and what the renderer builds pipelines
    /// for as the race loads (`RaceLoad::extension`). `ghost` builds the see-through ghost truck pipeline (Time Attack
    /// or a Hall of Fame ghost race).
    pub fn new(dress: Option<&Value>, loose_wheels: bool, ghost: bool) -> (Option<RaceScene>, Needs) {
        let scene = ExtensionScene::new(dress, loose_wheels, ghost);
        let needs = scene.needs();
        (needs.any().then(|| RaceScene { scene, looks: Vec::new(), loose: Vec::new(), sparks: Vec::new(), ghost: Vec::new() }), needs)
    }

    /// A replay's frame: the dressing alone (replay.js never calls `update` or `updateMarker`).
    pub fn still_frame(&self) -> omc_render::extensions::gpu::ExtensionFrame {
        self.scene.still_frame()
    }

    /// One frame (race.js after the camera is placed): the arrow, what the mode draws, the ghost; sent to the renderer.
    pub fn frame(&mut self, renderer: &mut Renderer, f: &SceneFrame) {
        let camera = MarkerCamera::from_game(f.camera.position, f.camera.forward, f.camera.up, f.camera.fov_deg, f.far);
        // From inside that truck's cab the roof does not hide an arrow above it (its inside faces are not drawn).
        let it = omc_rules::extensions::race_loader::extension_marker_target(f.state);
        let it_pose = usize::try_from(it).ok().and_then(|i| f.shown.get(i).map(|p| (i, p.pos)));
        let inside_it = f.in_cab && it_pose.is_some_and(|(i, _)| i == f.target);
        // A dev check (not stored): `OMC_DEBUG_SCENE=1` prints the arrow's truck and where it is, now and then.
        if std::env::var_os("OMC_DEBUG_SCENE").is_some() && (f.time * 2.0).fract() < f.dt * 2.0 {
            eprintln!("extension scene: arrow over {it} at {:?}, camera {:?}, ghosts {}", it_pose.map(|p| p.1), f.camera.position, f.ghosts.len());
        }
        self.scene.update_marker(it_pose.filter(|_| !inside_it).map(|(_, p)| p), &camera, f.time);
        let poses: Vec<Option<DrawnPose>> = f.shown.iter().map(|p| Some(DrawnPose { pos: p.pos, matrix: p.matrix, scale: p.scale })).collect();
        let from = f.shown.get(f.target).map(|p| p.pos);
        let world_ft = f.world_ft;
        let near = move |pos: [f64; 3]| omc_render::frame::nearest_copy(pos, from.unwrap_or(pos), world_ft);
        let input = CombatInput { state: f.state, poses: &poses, dt: f.dt, near: &near, floor_at: f.floor_at };
        let (mut frame, draw) = self.scene.update(&input, f.wheels);
        if let Some(e) = f.extra {
            frame.lit.extend_from_slice(&e.lit);
            frame.sprites.extend_from_slice(&e.sprites);
        }
        self.looks = draw.looks;
        self.loose = draw.loose;
        self.sparks = draw.sparks;
        renderer.upload_extension_scene(&frame);
        // Each ghost truck at the copy nearest the player's truck, shown only while it has a pose.
        self.ghost = f
            .ghosts
            .iter()
            .map(|(model, g)| {
                let at = f.shown.first().map_or(g.pose.pos, |p| omc_render::frame::nearest_copy(g.pose.pos, p.pos, world_ft));
                TruckDraw {
                    model: *model,
                    pose: TruckPose { pos: at, matrix: g.matrix, axles: g.pose.axles, steer: g.pose.steer, rear_steer: g.pose.rear_steer, tire_angles: g.pose.tires, scale: 1.0 },
                }
            })
            .collect();
    }
}
