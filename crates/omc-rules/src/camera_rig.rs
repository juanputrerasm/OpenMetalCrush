//! The race's camera, ported from OpenMTM2 `src/ui/screens/race.js` (`nextView`, `stepCameraTruck`, `tiltCamera`,
//! `turnCamera`, `cockpitTurn`, `placeCamera`, `placeCameraNow`): which view and which truck the camera is on, the View
//! keys' tilt and turn, the mouse's look, and where each view puts the eye. The 3D cockpit's eye and lens are
//! `crate::cockpit3d` (game/cockpit3d.js, render/cockpit3d.js `placeCamera`), which the app puts in place of the
//! cockpit view's when the truck has one. The free camera, the headset and the view-blocking meshes
//! (`clearStandingView`) come with later phases.
//!
//! Everything is in the game's frame (feet, x right, y up, z forward); the renderer converts.

use crate::camera_look::{turned_target, CameraLook, LookOptions};
use crate::cameras::{
    angle, blimp_camera, blimp_camera_no_course, camera_mode, fov_base, fov_for, mode_for_shortcut, next_in_list, race_camera,
    short_views, system_shortcut, system_views, zoom_to_fov, ChaseCamera, ChaseOptions, Look, Straight, CAMERA_CLEAR_FT, CAMERA_PITCH_MAX,
    CAMERA_PITCH_MIN, CAMERA_PITCH_RATE, CAMERA_TILT_RATE, COCKPIT_EYE,
};
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// The camera options (Options, Advanced, Cameras).
#[derive(Debug, Clone, PartialEq)]
pub struct RigSettings {
    pub camera_system: String,
    /// Z-mode cameras: the Inertia view joins the Camera key's views.
    pub z_mode_cameras: bool,
    /// The short cycle, when on: the views it holds.
    pub short_view_cycle: Option<Vec<u32>>,
    pub camera_clearance: bool,
    /// Field of view, degrees across a 4:3 screen (None: the game's 90).
    pub chase_fov: Option<f64>,
    /// "Reverse camera tilt".
    pub tilt_swap: bool,
    pub inertia_lens: bool,
    pub look: LookOptions,
    /// "Follow the slope" (OMC's own): the chase views keep their angle to the truck up and down hills.
    pub follow_slope: bool,
}

impl Default for RigSettings {
    fn default() -> Self {
        RigSettings {
            camera_system: crate::cameras::DEFAULT_CAMERA_SYSTEM.to_string(),
            z_mode_cameras: false,
            short_view_cycle: None,
            camera_clearance: false,
            chase_fov: None,
            tilt_swap: false,
            inertia_lens: false,
            look: LookOptions::default(),
            follow_slope: false,
        }
    }
}

/// The View keys held this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewKeys {
    pub view_left: bool,
    pub view_right: bool,
    pub camera_up: bool,
    pub camera_down: bool,
    /// Shift held (Z mode's zoom takes the tilt keys then).
    pub shift: bool,
    /// Backspace held: look back.
    pub look_back: bool,
}

/// The truck the camera is on, drawn (interpolated) this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchedTruck {
    pub pos: [f64; 3],
    /// Row-major body to world.
    pub matrix: [f64; 9],
    pub yaw: f64,
    pub course: usize,
    pub speed: f64,
}

/// Where the eye is and which way it looks, in game feet, and the vertical field of view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraView {
    pub position: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
    pub fov_deg: f64,
}

/// The world the cameras stand in: the ground, the course's straights and its centre.
pub struct CameraWorld<'a> {
    pub height: &'a dyn Fn(f64, f64) -> f64,
    pub straights: &'a [Straight],
    pub centroid: Option<[f64; 3]>,
    /// The race's surface models' `segment_hit` (omc-assets `surface_models`; race.js and replay.js `surfaceSight`):
    /// CP4 beta 0.54 hotfix 4's chase cameras keep out of them and follow a truck round a loop of them.
    pub surfaces: Option<crate::cameras::BlockedFn<'a>>,
}

/// The race's camera state.
#[derive(Debug, Clone)]
pub struct CameraRig {
    pub settings: RigSettings,
    /// The view (`viewMode`).
    pub view: u32,
    /// The truck the camera is on (`cameraTarget`).
    pub target: usize,
    last_view: Option<u32>,
    pitch_by: f64,
    heading_by: f64,
    chase: ChaseCamera,
    pub look: CameraLook,
    fov: f64,
    /// The instant replay's arrow keys (ui/screens/replay.js `turn`, `zoom`): radians the chase views are turned round
    /// the truck, and the factor on their distance, beside the race's own. 0 and 1 in a race.
    pub replay_turn: f64,
    pub replay_zoom: f64,
    /// The tilt kept for each view from the last races (race.js `keptTilt`, `settings.cameraTilt`), game units.
    kept_tilt: BTreeMap<u32, f64>,
    /// The turn round the truck kept for each view from the last races (View Left, View Right), radians (OMC: OpenMTM2
    /// starts each race from behind; docs/OPENMTM2_BUGS.md).
    kept_turn: BTreeMap<u32, f64>,
    /// A view's tilt, turn or the wheel's zoom changed since `take_kept`.
    kept_changed: bool,
}

fn mat_vec(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 0.0, 1.0] }
}

impl CameraRig {
    /// The views of the camera system; a saved view the Camera key reaches (one of them, or with the short cycle one
    /// of its views), else the system's third (or last). OpenMTM2 takes the system's views only, so a view of the short
    /// cycle outside them (the MTM2 Chase Near or Chase Far under OMTM2's cameras) started the next race in Chase Far
    /// (docs/OPENMTM2_BUGS.md).
    pub fn new(settings: RigSettings, saved_view: Option<u32>) -> CameraRig {
        let views = system_views(&settings.camera_system, settings.z_mode_cameras);
        let short = settings.short_view_cycle.as_ref().map(|list| short_views(Some(list))).unwrap_or_default();
        let view = saved_view.filter(|v| views.contains(v) || short.contains(v)).unwrap_or(views[2.min(views.len() - 1)]);
        let look = CameraLook::new(settings.look, None);
        CameraRig { settings, view, target: 0, last_view: None, pitch_by: 0.0, heading_by: 0.0, chase: ChaseCamera::new(), look, fov: 60.0, replay_turn: 0.0, replay_zoom: 1.0, kept_tilt: BTreeMap::new(), kept_turn: BTreeMap::new(), kept_changed: false }
    }

    /// The tilt of each view and the wheel's zoom of each view kept from the last races (race.js `keptTilt`,
    /// `createCameraLook`'s `saved`: `settings.cameraTilt`, `settings.cameraZoom`).
    pub fn keep(&mut self, tilts: BTreeMap<u32, f64>, zooms: &BTreeMap<u32, f64>) {
        self.kept_tilt = tilts.into_iter().filter(|(_, v)| v.is_finite()).collect();
        self.look = CameraLook::new(self.settings.look, Some(zooms));
        self.last_view = None;
    }

    /// Each view's turn round the truck kept from the last races (`settings.camera_turn`).
    pub fn keep_turns(&mut self, turns: BTreeMap<u32, f64>) {
        self.kept_turn = turns.into_iter().filter(|(_, v)| v.is_finite()).collect();
        self.last_view = None;
    }

    /// Each view's turn round the truck, to keep for the next races.
    pub fn kept_turns(&self) -> &BTreeMap<u32, f64> {
        &self.kept_turn
    }

    /// The tilts and zooms to keep for the next races, when either changed since the last ask (race.js: saved once
    /// the wheel or the keys rest).
    pub fn take_kept(&mut self) -> Option<(BTreeMap<u32, f64>, BTreeMap<u32, f64>)> {
        std::mem::take(&mut self.kept_changed).then(|| (self.kept_tilt.clone(), self.look.zooms().clone()))
    }

    /// The tilt kept for a view, held to the pitches it allows (`keptTilt`); 0 for none.
    fn kept_tilt_of(&self, mode: u32) -> f64 {
        let (Some(base), Some(kept)) = (camera_mode(mode).map(|m| m.pitch), self.kept_tilt.get(&mode)) else { return 0.0 };
        kept.clamp(CAMERA_PITCH_MIN - base, CAMERA_PITCH_MAX - base)
    }

    /// The chase camera starts afresh (replay.js `chase.reset()`: another truck watched).
    pub fn reset_chase(&mut self) {
        self.chase.reset();
    }

    /// The view is placed as if newly picked on the next frame (replay.js `lastView = -1`: the free camera put away).
    pub fn reset_view(&mut self) {
        self.last_view = None;
    }

    /// The Camera key's views: the camera system's, with the Inertia view under Z-mode cameras.
    pub fn view_list(&self) -> Vec<u32> {
        system_views(&self.settings.camera_system, self.settings.z_mode_cameras)
    }

    /// The Camera key (or a number key's `shortcut`): the next view, or with Shift the one before. Returns the view's
    /// name for the caption.
    pub fn next_view(&mut self, shortcut: Option<u32>, back: bool) -> &'static str {
        self.view = match (shortcut, &self.settings.short_view_cycle) {
            (Some(s), _) => s,
            (None, Some(list)) => next_in_list(self.view, &short_views(Some(list)), back),
            (None, None) => next_in_list(self.view, &self.view_list(), back),
        };
        self.view_name()
    }

    /// A number key: the view it picks in the camera system, or None.
    pub fn shortcut(&self, code: &str, combination: bool) -> Option<u32> {
        system_shortcut(&self.settings.camera_system, mode_for_shortcut(code, combination))
    }

    pub fn view_name(&self) -> &'static str {
        camera_mode(self.view).map(|m| m.name).unwrap_or("")
    }

    /// The game's Camera key (K): the camera on the truck `way` from the one it is on, round the field (0x52cd90); not in
    /// the cockpit.
    pub fn step_truck(&mut self, way: i64, trucks: usize) {
        if self.view == 0 || trucks == 0 {
            return;
        }
        let n = trucks as i64;
        self.target = (((self.target as i64 + way) % n + n) % n) as usize;
    }

    /// Tilt the chase camera while Camera up or down is held (or the pad's right stick), at the game's rate.
    fn tilt(&mut self, keys: ViewKeys, pad_tilt: f64, dt: f64) {
        let Some(base) = camera_mode(self.view).map(|m| m.pitch) else { return };
        if dt <= 0.0 || keys.shift {
            return;
        }
        let mut way = (keys.camera_up as i32 - keys.camera_down as i32) as f64;
        if self.settings.tilt_swap {
            way = -way;
        }
        if way == 0.0 {
            way = pad_tilt;
        }
        if way == 0.0 {
            return;
        }
        self.pitch_by = (self.pitch_by + way * CAMERA_TILT_RATE * dt).clamp(CAMERA_PITCH_MIN - base, CAMERA_PITCH_MAX - base);
        // Kept for this view in the next races, as the wheel's zoom is (the game's sticky view keeps one view's pitch,
        // 0x52b780).
        self.kept_tilt.insert(self.view, self.pitch_by.round());
        self.kept_changed = true;
    }

    /// View Left and View Right turn the chase camera round the truck, a quarter turn a second (`0x52cd90`).
    fn turn(&mut self, keys: ViewKeys, dt: f64) {
        if dt <= 0.0 || !camera_mode(self.view).is_some_and(|m| m.dist > 0.0) {
            return;
        }
        let way = (keys.view_left as i32 - keys.view_right as i32) as f64;
        if way != 0.0 {
            self.heading_by = (self.heading_by + way * angle(CAMERA_PITCH_RATE) * dt.min(0.1)) % (PI * 2.0);
            self.kept_turn.insert(self.view, self.heading_by);
            self.kept_changed = true;
        }
    }

    /// The head's turn in the cockpit (game angle units, `0x4ec530`): View Back (or Backspace) 0x8000, View Right
    /// 0x4000, View Left 0xc000, held; Left over Right over Back.
    pub fn cockpit_turn(&self, keys: ViewKeys) -> f64 {
        if self.view != 0 {
            return 0.0;
        }
        if keys.view_left {
            0xc000 as f64
        } else if keys.view_right {
            0x4000 as f64
        } else if keys.camera_down || self.look.back() {
            0x8000 as f64
        } else {
            0.0
        }
    }

    /// The mouse moved: look round, on the views that are not the cockpit, BlimpCam or RaceCam.
    pub fn mouse_move(&mut self, dx: f64, dy: f64, buttons_held: bool) {
        if self.view != 0 && self.view != 3 && self.view != 4 && crate::camera_look::looks_with(self.look.options, buttons_held) {
            self.look.move_by(dx, dy);
        }
    }

    /// The wheel: zoom the view (not the cockpit).
    pub fn wheel(&mut self, delta_y: f64) {
        if self.view != 0 && self.look.wheel(self.view, delta_y).is_some() {
            self.kept_changed = true;
        }
    }

    /// Places the camera for this frame (`placeCamera`).
    pub fn frame(&mut self, p: &WatchedTruck, keys: ViewKeys, pad_tilt: f64, dt: f64, world: &CameraWorld) -> CameraView {
        let base_fov = fov_base(self.settings.chase_fov);
        if self.last_view != Some(self.view) {
            self.last_view = Some(self.view);
            self.pitch_by = self.kept_tilt_of(self.view);
            self.heading_by = if camera_mode(self.view).is_some_and(|m| m.dist > 0.0) { self.kept_turn.get(&self.view).copied().unwrap_or(0.0) } else { 0.0 };
            self.look.reset();
            if !camera_mode(self.view).is_some_and(|m| m.dist > 0.0) {
                self.chase.reset();
            }
            self.fov = fov_for(self.view, base_fov);
        }
        self.tilt(keys, pad_tilt, dt);
        self.turn(keys, dt);
        self.look.set_back(keys.look_back);
        self.look.step(dt);
        if self.view == 0 {
            // The cockpit: the eye 4 ft up and 1 ft ahead of the truck's origin, turning with the whole body
            // (0x553cf0), the head turned by the View keys.
            let e = mat_vec(&p.matrix, COCKPIT_EYE);
            let t = angle(self.cockpit_turn(keys));
            return CameraView {
                position: [p.pos[0] + e[0], p.pos[1] + e[1], p.pos[2] + e[2]],
                forward: mat_vec(&p.matrix, [t.sin(), 0.0, t.cos()]),
                up: mat_vec(&p.matrix, [0.0, 1.0, 0.0]),
                fov_deg: self.fov,
            };
        }
        let mode = self.view;
        let stood = match mode {
            3 => Some(match world.centroid {
                Some(c) => blimp_camera(p.pos, c),
                None => blimp_camera_no_course(p.pos, p.yaw, world.height),
            }),
            4 => Some(race_camera(world.straights, p.pos, p.course, world.height, 32.0).unwrap_or_else(|| blimp_camera_no_course(p.pos, p.yaw, world.height))),
            _ => None,
        };
        let (position, target, zoom) = match stood {
            // These two stand still and frame the truck: the mouse turns their gaze and the wheel changes their lens.
            Some(s) => (
                s.position,
                turned_target(s.position, s.target, self.look.yaw(), self.look.pitch()),
                Some(s.zoom.unwrap_or(1.0) * self.look.zoom(mode)),
            ),
            None => {
                let o = ChaseOptions {
                    turn: self.heading_by + self.replay_turn,
                    scale: self.replay_zoom * self.look.zoom(mode),
                    speed_ft: p.speed,
                    pitch_by: self.pitch_by,
                    clear_ft: if self.settings.camera_clearance { CAMERA_CLEAR_FT } else { 0.0 },
                    look: Some(Look { yaw: self.look.yaw(), pitch: self.look.pitch() }),
                    solid: None,
                    blocked: None,
                    inertia_lens: self.settings.inertia_lens,
                    surfaces: world.surfaces,
                    matrix: Some(p.matrix),
                    follow_slope: self.settings.follow_slope,
                };
                match self.chase.update(mode, p.pos, p.yaw, world.height, dt, &o) {
                    Some(c) => (c.position, c.target, c.zoom),
                    None => (p.pos, [p.pos[0], p.pos[1], p.pos[2] + 1.0], None),
                }
            }
        };
        if let Some(z) = zoom {
            self.fov = zoom_to_fov(z, base_fov);
        }
        CameraView {
            position,
            forward: normalize([target[0] - position[0], target[1] - position[1], target[2] - position[2]]),
            up: [0.0, 1.0, 0.0],
            fov_deg: self.fov,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn truck() -> WatchedTruck {
        WatchedTruck { pos: [100.0, 10.0, 100.0], matrix: IDENTITY, yaw: 0.0, course: 0, speed: 0.0 }
    }

    #[test]
    fn starts_on_the_systems_third_view_and_steps_round() {
        let mut rig = CameraRig::new(RigSettings::default(), None);
        assert_eq!(rig.view, 14, "OMTM2's Chase Far");
        rig.next_view(None, false);
        assert_eq!(rig.view, 0);
        rig.next_view(None, true);
        assert_eq!(rig.view, 14);
        assert_eq!(rig.shortcut("Digit2", false), Some(19));
    }

    /// A view of the short cycle outside the system's views is the next race's view too (OpenMTM2 started Chase Far).
    #[test]
    fn the_short_cycles_view_is_kept_for_the_next_race() {
        let short = RigSettings { short_view_cycle: Some(vec![0, 1, 2]), ..Default::default() };
        assert_eq!(CameraRig::new(short.clone(), Some(1)).view, 1, "MTM2's Chase Near under OMTM2's cameras");
        assert_eq!(CameraRig::new(RigSettings::default(), Some(1)).view, 14, "not a view the Camera key reaches");
        assert_eq!(CameraRig::new(short, Some(5)).view, 14);
    }

    /// Each view's turn round the truck (View Left, View Right) is kept for the next races (OMC, user 2026-12-07).
    #[test]
    fn each_views_turn_round_the_truck_is_kept() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { height: &flat, straights: &[], centroid: None, surfaces: None };
        let mut rig = CameraRig::new(RigSettings::default(), Some(14));
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        for _ in 0..30 {
            rig.frame(&truck(), ViewKeys { view_left: true, ..Default::default() }, 0.0, 0.05, &world);
        }
        assert!(rig.take_kept().is_some(), "a turn is something to keep");
        let turned = rig.kept_turns().get(&14).copied().expect("Chase Far's turn");
        assert!(turned.abs() > 0.5);
        // The next race: a new rig given the kept turns starts Chase Far turned as it was left.
        let mut next = CameraRig::new(RigSettings::default(), Some(14));
        next.keep_turns(rig.kept_turns().clone());
        next.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(next.heading_by, turned);
    }

    /// Each view's tilt and wheel zoom are kept for the next races (race.js `keptTilt`, `cameraZoom`).
    #[test]
    fn each_views_tilt_and_zoom_are_kept() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { height: &flat, straights: &[], centroid: None, surfaces: None };
        let mut rig = CameraRig::new(RigSettings::default(), Some(14));
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert!(rig.take_kept().is_none(), "nothing changed");
        rig.wheel(100.0);
        rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.1, &world);
        let (tilts, zooms) = rig.take_kept().expect("kept");
        assert!(tilts[&14] != 0.0 && zooms[&14] > 1.0, "{tilts:?} {zooms:?}");
        assert!(rig.take_kept().is_none(), "asked once");
        // The next race starts each view where it was left.
        let mut next = CameraRig::new(RigSettings::default(), Some(14));
        next.keep(tilts.clone(), &zooms);
        next.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(next.pitch_by, tilts[&14]);
        assert_eq!(next.look.zoom(14), zooms[&14]);
        // Another view starts level, at its own distance.
        next.next_view(None, false);
        next.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!((next.pitch_by, next.look.zoom(next.view)), (0.0, 1.0));
    }

    #[test]
    fn the_cockpit_looks_along_the_body_and_turns_the_head() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(0));
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { height: &flat, straights: &[], centroid: None, surfaces: None };
        let v = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(v.position, [100.0, 14.0, 101.0]);
        assert_eq!(v.forward, [0.0, 0.0, 1.0]);
        let right = rig.frame(&truck(), ViewKeys { view_right: true, ..Default::default() }, 0.0, 0.016, &world);
        assert!((right.forward[0] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_chase_view_looks_at_the_truck_and_tilts_with_the_keys() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(2));
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { height: &flat, straights: &[], centroid: None, surfaces: None };
        let v = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert!(v.position[2] < 100.0 && v.forward[2] > 0.0);
        let up = rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.5, &world);
        assert!(up.position[1] > v.position[1]);
        rig.step_truck(-1, 8);
        assert_eq!(rig.target, 7);
    }

    /// "Inertia widens the lens" opens Z mode's Inertia view (10) as the truck speeds up, and only that view: the EVO
    /// camera system's Inertia (15) keeps its lens.
    #[test]
    fn inertia_widens_the_lens_of_z_modes_inertia_view_only() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { height: &flat, straights: &[], centroid: None, surfaces: None };
        let fov_at = |view: u32, lens: bool, speed: f64| {
            let mut rig = CameraRig::new(RigSettings { z_mode_cameras: true, inertia_lens: lens, camera_system: if view == 15 { "evo".into() } else { "mtm2".into() }, ..Default::default() }, Some(view));
            let mut v = rig.frame(&WatchedTruck { speed, ..truck() }, ViewKeys::default(), 0.0, 0.016, &world);
            for _ in 0..600 {
                v = rig.frame(&WatchedTruck { speed, ..truck() }, ViewKeys::default(), 0.0, 0.016, &world);
            }
            v.fov_deg
        };
        let (slow, fast) = (fov_at(10, true, 0.0), fov_at(10, true, 100.0));
        assert!(fast > slow + 30.0, "Z mode's Inertia: {slow} to {fast} degrees");
        let (slow, fast) = (fov_at(15, true, 0.0), fov_at(15, true, 100.0));
        assert!((fast - slow).abs() < 1e-6, "EVO Inertia: {slow} to {fast} degrees");
    }
}
