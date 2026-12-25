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
    short_views, shortcut_views, system_views, zoom_to_fov, ChaseCamera, ChaseOptions, Look, Straight, CAMERA_CLEAR_FT, CAMERA_PITCH_MAX,
    CAMERA_PITCH_MIN, CAMERA_PITCH_RATE, CAMERA_TILT_RATE, COCKPIT_EYE, HOOD_MODE,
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
    pub advanced_follow_hill: bool,
    pub momentary_cockpit_look_back: bool,
    pub momentary_external_look_back: bool,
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
            advanced_follow_hill: false,
            momentary_cockpit_look_back: true,
            momentary_external_look_back: true,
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
    pub zoom_in: bool,
    pub zoom_out: bool,
    /// Look Forward and Look Back held, from either keyboard or gamepad.
    pub look_forward: bool,
    pub look_back: bool,
    /// Race bindings, rather than the replay's independent hold-to-look-back shortcut.
    pub race_direction_controls: bool,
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
    pub deck: Option<crate::cameras::DeckFn<'a>>,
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
    cockpit_look: (f64, f64),
    cockpit_back: bool,
    /// A View or Camera Up/Down key is held in the cockpit: the head turns from straight ahead, the mouse's look set
    /// aside until it is let go, as Look Back is (user 2026-12-17).
    cockpit_keys: bool,
    /// The 2D cockpit's art is drawn over the view: its four pictures are the cab, so the mouse does not look round
    /// (user 2026-12-17). The app sets it each frame.
    pub cockpit_art: bool,
    /// The last discrete Look Forward/Back press, applied after any pending view initialization.
    direction_press: Option<(u32, bool)>,
    /// An external rear view held temporarily; never stored as a persistent orbit.
    temporary_external_back: bool,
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
    /// Each truck's Hood eye in its body frame (`cameras::evo_hood_eye`), an Evolution vehicle's; None for the others
    /// (OMC only, user 2026-12-14). The Hood view is in the Camera key's views while the watched truck has one.
    pub hood_eyes: Vec<Option<[f64; 3]>>,
    /// The trucks' size against their own (Tiny trucks): the eyes in the body and the chase views' distances go by it.
    pub truck_scale: f64,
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
        // Not the Hood, which not every vehicle has (EVO's list names it first): `set_hood_eyes` brings a saved one back.
        let views: Vec<u32> = system_views(&settings.camera_system, settings.z_mode_cameras).into_iter().filter(|&v| v != HOOD_MODE.id).collect();
        let short = settings.short_view_cycle.as_ref().map(|list| short_views(Some(list))).unwrap_or_default();
        let view = saved_view.filter(|v| views.contains(v) || short.contains(v)).unwrap_or(views[2.min(views.len() - 1)]);
        let look = CameraLook::new(settings.look, None);
        CameraRig { settings, view, truck_scale: 1.0, target: 0, last_view: None, pitch_by: 0.0, heading_by: 0.0, cockpit_look: (0.0, 0.0), cockpit_back: false, cockpit_keys: false, cockpit_art: false, direction_press: None, temporary_external_back: false, chase: ChaseCamera::new(), look, fov: 60.0, replay_turn: 0.0, replay_zoom: 1.0, kept_tilt: BTreeMap::new(), kept_turn: BTreeMap::new(), kept_changed: false, hood_eyes: Vec::new() }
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
        if matches!(mode, 3 | 4) {
            // Fixed cameras turn their gaze rather than orbiting the truck.
            let limit = crate::camera_look::LOOK_PITCH_MAX / std::f64::consts::TAU * 65536.0;
            kept.clamp(-limit, limit)
        } else {
            kept.clamp(CAMERA_PITCH_MIN - base, CAMERA_PITCH_MAX - base)
        }
    }

    /// The chase camera starts afresh (replay.js `chase.reset()`: another truck watched).
    pub fn reset_chase(&mut self) {
        self.chase.reset();
    }

    /// The view is placed as if newly picked on the next frame (replay.js `lastView = -1`: the free camera put away).
    pub fn recenter_camera(&mut self) {
        self.pitch_by = 0.0;
        self.heading_by = 0.0;
        self.cockpit_look = (0.0, 0.0);
        self.cockpit_back = false;
        self.direction_press = None;
        self.temporary_external_back = false;
        self.kept_tilt.remove(&self.view);
        self.kept_turn.remove(&self.view);
        self.look.reset_zoom(self.view);
        self.look.reset();
        self.look.set_back(false);
        self.chase.reset();
        self.kept_changed = true;
    }

    /// A forward/backward press selects the absolute direction, independent of the orbit controls.
    /// Chase cameras keep their height and distance; even a normally side-facing view can face forward/back.
    pub fn select_direction(&mut self, back: bool) {
        if self.view == 0 || self.view == HOOD_MODE.id {
            self.cockpit_look = (0.0, 0.0);
            self.cockpit_back = back;
            return;
        }
        let Some(mode) = camera_mode(self.view) else { return };
        self.heading_by = (if back { PI } else { 0.0 }) - angle(mode.offset);
        self.kept_turn.insert(self.view, self.heading_by);
        self.kept_changed = true;
        self.look.reset();
        self.look.set_back(false);
        self.chase.reset();
    }

    /// Queue a race direction press. Momentary rear views are driven by held input instead.
    pub fn press_direction(&mut self, back: bool) {
        self.direction_press = Some((self.view, back));
    }

    fn step_race_direction(&mut self, keys: ViewKeys) {
        let press = self.direction_press.take();
        if !keys.race_direction_controls {
            self.temporary_external_back = false;
            return;
        }
        let momentary = if self.view == 0 { self.settings.momentary_cockpit_look_back } else { self.settings.momentary_external_look_back };
        if let Some((_, back)) = press.filter(|(v, _)| *v == self.view) {
            if !back || !momentary {
                self.select_direction(back);
            }
        }
        let back_now = self.view != 0 && momentary && keys.look_back && !keys.look_forward;
        if back_now != self.temporary_external_back {
            // On either edge discard the chase's smoothing, so it looks back and forth at once, not swung round by its lag.
            // The rear-facing heading is used only while held: the view's own turn is untouched and nothing is kept, so
            // let go it faces as it did, a view turned to the side too (OMC, user 2026-12-17).
            self.temporary_external_back = back_now;
            if self.view == HOOD_MODE.id {
                self.cockpit_look = (0.0, 0.0);
                self.cockpit_back = false;
            } else {
                self.chase.reset();
            }
        }
    }

    pub fn reset_view(&mut self) {
        self.last_view = None;
    }

    /// The Camera key's views: the camera system's, with the Inertia view under Z-mode cameras.
    pub fn view_list(&self) -> Vec<u32> {
        let mut views = system_views(&self.settings.camera_system, self.settings.z_mode_cameras);
        // An Evolution vehicle's Hood after the cockpit (first in EVO's list, as 4x42.exe numbers it); a vehicle without
        // one goes without it.
        if self.hood_eye().is_none() {
            views.retain(|&v| v != HOOD_MODE.id);
        } else if !views.contains(&HOOD_MODE.id) {
            let at = views.iter().position(|&v| v == 0).map_or(0, |i| i + 1);
            views.insert(at, HOOD_MODE.id);
        }
        views
    }

    /// The watched truck's Hood eye, when it is an Evolution vehicle.
    pub fn hood_eye(&self) -> Option<[f64; 3]> {
        self.hood_eyes.get(self.target).copied().flatten()
    }

    /// The trucks' Hood eyes (by race slot) for this race; a saved Hood view comes back when the player's has one.
    pub fn set_hood_eyes(&mut self, eyes: Vec<Option<[f64; 3]>>, saved_view: Option<u32>) {
        self.hood_eyes = eyes;
        if saved_view == Some(HOOD_MODE.id) && self.hood_eye().is_some() {
            self.view = HOOD_MODE.id;
        }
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

    /// A number key: the matching view in the active short cycle, or the original system's slots.
    pub fn shortcut(&self, code: &str, combination: bool) -> Option<u32> {
        let index = mode_for_shortcut(code, combination)?;
        shortcut_views(&self.settings.camera_system, self.settings.short_view_cycle.as_deref()).get(index).copied()
    }

    /// The caption must name the actual selected view, including its camera system, even in a mixed short cycle.
    pub fn display_name(&self, strings: &crate::strings::Strings) -> String {
        camera_mode(self.view).map(|m| crate::cameras::camera_display_name(m, strings)).unwrap_or_default()
    }

    pub fn view_name(&self) -> &'static str {
        camera_mode(self.view).map(|m| m.name).unwrap_or("")
    }

    /// The game's Camera key (K): the camera on the truck `way` from the one it is on, round the field (0x52cd90); not in
    /// the cockpit.
    pub fn step_truck(&mut self, way: i64, trucks: usize) {
        if self.view == 0 || self.view == HOOD_MODE.id || trucks == 0 {
            return;
        }
        let n = trucks as i64;
        self.target = (((self.target as i64 + way) % n + n) % n) as usize;
    }

    /// Tilt the chase camera while Camera up or down is held (or the pad's right stick), at the game's rate.
    fn tilt(&mut self, keys: ViewKeys, pad_tilt: f64, dt: f64) {
        let Some(base) = camera_mode(self.view).map(|m| m.pitch) else { return };
        if self.view == 0 || dt <= 0.0 {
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
        let (min, max) = if matches!(self.view, 3 | 4) {
            let limit = crate::camera_look::LOOK_PITCH_MAX / std::f64::consts::TAU * 65536.0;
            (-limit, limit)
        } else {
            (CAMERA_PITCH_MIN - base, CAMERA_PITCH_MAX - base)
        };
        self.pitch_by = (self.pitch_by + way * CAMERA_TILT_RATE * dt).clamp(min, max);
        // Kept for this view in the next races, as the wheel's zoom is (the game's sticky view keeps one view's pitch,
        // 0x52b780).
        self.kept_tilt.insert(self.view, self.pitch_by.round());
        self.kept_changed = true;
    }

    /// View Left and View Right turn the chase camera round the truck, a quarter turn a second (`0x52cd90`).
    fn turn(&mut self, keys: ViewKeys, pad_turn: f64, dt: f64) {
        if dt <= 0.0 || self.view == 0 || camera_mode(self.view).is_none() {
            return;
        }
        let key_way = (keys.view_left as i32 - keys.view_right as i32) as f64;
        let way = if key_way != 0.0 { key_way } else { -pad_turn };
        // For fixed cameras the input rotates the gaze, not the eye's position around the truck.
        let way = if matches!(self.view, 3 | 4) { -way } else { way };
        if way != 0.0 {
            self.heading_by = (self.heading_by + way * angle(CAMERA_PITCH_RATE) * dt.min(0.1)) % (PI * 2.0);
            self.kept_turn.insert(self.view, self.heading_by);
            self.kept_changed = true;
        }
    }

    /// The cockpit's rear-view shortcut and the separate smooth head offsets, in radians: the keys' or the pad's, plus
    /// the mouse's (free look in the cockpit, user 2026-12-15; the mouse turns right for a positive yaw here, the
    /// other way round from the chase views' `CameraLook` yaw).
    pub fn cockpit_angles(&self) -> (f64, (f64, f64)) {
        let (yaw, pitch) = self.cockpit_look;
        let turn = if self.cockpit_back { PI } else { 0.0 };
        if self.cockpit_keys || self.cockpit_art {
            return (turn, (yaw, pitch));
        }
        (turn, (yaw - self.look.mouse_yaw(), (pitch + self.look.pitch()).clamp(-crate::camera_look::LOOK_PITCH_MAX, crate::camera_look::LOOK_PITCH_MAX)))
    }

    /// The original 2D dashboard only has four pictures; choose the nearest of those panels.
    pub fn cockpit_panel_turn(&self) -> u32 {
        if self.view != 0 {
            return 0;
        }
        let (turn, (yaw, _)) = self.cockpit_angles();
        (((turn + yaw) / (PI / 2.0)).round() as i32).rem_euclid(4) as u32 * 0x4000
    }

    fn step_cockpit(&mut self, keys: ViewKeys, pad_tilt: f64, pad_turn: f64, dt: f64) {
        let momentary = !keys.race_direction_controls || self.settings.momentary_cockpit_look_back;
        if momentary {
            self.cockpit_back = keys.look_back && !keys.look_forward;
        }
        if keys.look_forward || keys.look_back {
            // Direction keys centre the head. In latched mode the press sets the direction;
            // releasing it leaves the direction alone.
            self.cockpit_look = (0.0, 0.0);
            self.cockpit_keys = true;
            return;
        }
        // Looking back stays as the Look Back option says (#25: held, or latched by the press).
        let was_keys = self.cockpit_keys;
        self.cockpit_keys = keys.view_left || keys.view_right || keys.camera_up || keys.camera_down;
        let x = (keys.view_right as i32 - keys.view_left as i32) as f64;
        let y = (keys.camera_up as i32 - keys.camera_down as i32) as f64;
        let y = if self.settings.tilt_swap { -y } else { y };
        let stick = (if keys.view_left || keys.view_right { x } else { pad_turn },
            if keys.camera_up || keys.camera_down { y } else { pad_tilt });
        // The keys turn the head at once, and let go it faces ahead at once, as Look Back does: no swing between
        // (user 2026-12-18). The pad's stick still eases it.
        self.cockpit_look = if self.cockpit_keys || was_keys {
            crate::cockpit3d::cockpit_look_target(stick)
        } else {
            crate::cockpit3d::step_cockpit_look(self.cockpit_look, Some(stick), dt)
        };
    }

    /// The mouse moved: look round, on every view but BlimpCam and RaceCam: round the truck on the chase views, round
    /// the cab in the cockpit (3D, 2D or none) and the Hood (user 2026-12-15).
    pub fn mouse_move(&mut self, dx: f64, dy: f64, buttons_held: bool) {
        if !self.temporary_external_back && self.view != 3 && self.view != 4 && !(self.view == 0 && self.cockpit_art) && crate::camera_look::looks_with(self.look.options, buttons_held) {
            self.look.move_by(dx, dy);
        }
    }

    /// The wheel: zoom the view, including the cockpit's lens, but not the fixed Hood view.
    pub fn wheel(&mut self, delta_y: f64) {
        if self.view != HOOD_MODE.id && self.look.wheel(self.view, delta_y).is_some() {
            self.kept_changed = true;
        }
    }

    /// Held keyboard/gamepad zoom: smooth, time-based, and shared with the wheel's stored zoom.
    fn step_zoom(&mut self, keys: ViewKeys, dt: f64) {
        let way = (keys.zoom_out as i32 - keys.zoom_in as i32) as f64;
        if self.view != HOOD_MODE.id && dt > 0.0 && way != 0.0 && self.look.scale_zoom(self.view, 2.0_f64.powf(way * dt.min(0.1))) {
            self.kept_changed = true;
        }
    }

    /// Apply the cockpit zoom to either the fallback lens or a 3D layout's own field of view.
    pub fn cockpit_zoomed_fov(&self, base_fov: f64) -> f64 {
        zoom_to_fov(self.look.zoom(0), base_fov)
    }

    /// Places the camera for this frame (`placeCamera`).
    pub fn frame(&mut self, p: &WatchedTruck, keys: ViewKeys, pad_tilt: f64, dt: f64, world: &CameraWorld) -> CameraView {
        self.frame_with_pad_turn(p, keys, pad_tilt, 0.0, dt, world)
    }

    pub fn frame_with_pad_turn(&mut self, p: &WatchedTruck, keys: ViewKeys, pad_tilt: f64, pad_turn: f64, dt: f64, world: &CameraWorld) -> CameraView {
        let base_fov = fov_base(self.settings.chase_fov);
        if self.last_view != Some(self.view) {
            self.last_view = Some(self.view);
            self.pitch_by = self.kept_tilt_of(self.view);
            self.heading_by = if self.view != 0 { self.kept_turn.get(&self.view).copied().unwrap_or(0.0) } else { 0.0 };
            self.cockpit_look = (0.0, 0.0);
            self.cockpit_back = false;
            self.temporary_external_back = false;
            self.look.reset();
            if !camera_mode(self.view).is_some_and(|m| m.dist > 0.0) {
                self.chase.reset();
            }
            self.fov = fov_for(self.view, base_fov);
        }
        let was_external_back = self.temporary_external_back;
        self.step_race_direction(keys);
        self.step_zoom(keys, dt);
        // Custom Patch: the rear preview is temporary. Do not overwrite the saved pan/tilt
        // or let the mouse's automatic return run out while the previous view is hidden.
        // On the first frame back, restore the previous orbit exactly, then resume controls.
        if !self.temporary_external_back && !was_external_back {
            self.tilt(keys, pad_tilt, dt);
            self.turn(keys, pad_turn, dt);
            self.look.step(dt);
        }
        self.look.set_back(!keys.race_direction_controls && keys.look_back);
        if self.view == 0 {
            // The fallback cockpit and the 3D cockpit share exactly the same head motion.
            self.step_cockpit(keys, pad_tilt, pad_turn, dt);
            let (turn, (yaw, pitch)) = self.cockpit_angles();
            let eye = crate::cockpit3d::cockpit_camera(&p.matrix, p.pos, COCKPIT_EYE.map(|v| v * self.truck_scale), turn, yaw, pitch);
            return CameraView { position: eye.position, forward: eye.forward, up: eye.up, fov_deg: self.cockpit_zoomed_fov(self.fov) };
        }
        if self.view == HOOD_MODE.id {
            // The Hood (4x42.exe 0x5f3920): rigid on the body, no lag, looking along it; the cockpit's eye for a truck
            // without one (the camera stepped onto another truck).
            // The mouse looks round from there as in the cockpit; Backspace looks back.
            let turn = if self.temporary_external_back || self.cockpit_back || self.look.back() { PI } else { 0.0 };
            let eye = crate::cockpit3d::cockpit_camera(&p.matrix, p.pos, self.hood_eye().unwrap_or(COCKPIT_EYE).map(|v| v * self.truck_scale), turn, -self.look.mouse_yaw(), self.look.pitch());
            return CameraView { position: eye.position, forward: eye.forward, up: eye.up, fov_deg: self.fov };
        }
        let mode = self.view;
        let heading_by = if self.temporary_external_back {
            camera_mode(mode).map_or(self.heading_by, |m| PI - angle(m.offset))
        } else {
            self.heading_by
        };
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
                turned_target(s.position, s.target, heading_by + if self.temporary_external_back { 0.0 } else { self.look.yaw() }, angle(self.pitch_by) + self.look.pitch()),
                Some(s.zoom.unwrap_or(1.0) * self.look.zoom(mode)),
            ),
            None => {
                // Held back: from the view's own forward (`select_direction`'s), the look's half turn making it straight back.
                let turn = match camera_mode(mode).filter(|_| self.look.back()) {
                    Some(m) => -angle(m.offset),
                    None => heading_by,
                };
                let o = ChaseOptions {
                    turn: turn + self.replay_turn,
                    scale: self.replay_zoom * self.look.zoom(mode),
                    speed_ft: p.speed,
                    pitch_by: self.pitch_by,
                    clear_ft: if self.settings.camera_clearance { CAMERA_CLEAR_FT } else { 0.0 },
                    look: Some(Look { yaw: if self.temporary_external_back { 0.0 } else { self.look.yaw() }, pitch: self.look.pitch() }),
                    solid: None,
                    blocked: None,
                    inertia_lens: self.settings.inertia_lens,
                    surfaces: world.surfaces,
                    deck: world.deck,
                    matrix: Some(p.matrix),
                    follow_slope: self.settings.follow_slope,
                    advanced_follow_hill: self.settings.advanced_follow_hill,
                    truck_scale: self.truck_scale,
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

    #[test]
    fn number_keys_follow_the_selected_short_cycle() {
        let settings = RigSettings { short_view_cycle: Some(vec![0, 19, 14, 17, 18]), ..Default::default() };
        let mut rig = CameraRig::new(settings, None);
        // The list's display order, not the order in which checkboxes were clicked.
        assert_eq!(rig.shortcut("Digit1", false), Some(0));
        assert_eq!(rig.shortcut("Digit2", false), Some(19));
        assert_eq!(rig.shortcut("Numpad3", false), Some(14));
        assert_eq!(rig.shortcut("Digit4", false), Some(17));
        assert_eq!(rig.shortcut("Numpad5", false), Some(18));
        assert_eq!(rig.shortcut("Digit6", false), None);
        assert_eq!(rig.shortcut("Digit4", true), None);
        let slot = rig.shortcut("Digit4", false);
        rig.next_view(slot, false);
        assert_eq!(rig.view, 17);
        assert_eq!(rig.display_name(&crate::strings::Strings::default()), "Chase Near (EVO)");
        rig.next_view(None, true);
        assert_eq!(rig.view, 14);
        assert_eq!(rig.display_name(&crate::strings::Strings::default()), "Chase Far (OMTM2)");
        rig.settings.short_view_cycle = Some(crate::cameras::short_view_choices().iter().map(|m| m.id).collect());
        assert_eq!(rig.shortcut("Digit0", false), Some(9));
        assert_eq!(rig.shortcut("Numpad0", false), Some(9));
        rig.next_view(Some(9), false);
        rig.next_view(None, false);
        assert_eq!(rig.view, 10, "V still reaches the eleventh selected view");
        rig.settings.short_view_cycle = None;
        assert_eq!(rig.shortcut("Digit2", false), Some(19));
        assert_eq!(rig.shortcut("Digit4", false), None);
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
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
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

    /// The mouse looks round the cab in the cockpit and from the Hood, as on the chase views (user 2026-12-15): moved
    /// right the eye turns right, moved up it looks up, and it eases back once the mouse rests.
    #[test]
    fn the_mouse_looks_round_the_cockpit_and_the_hood() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        for view in [0, HOOD_MODE.id] {
            let mut rig = CameraRig::new(RigSettings::default(), Some(14));
            rig.view = view;
            let ahead = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world).forward;
            assert!(ahead[2] > 0.99, "view {view}: straight ahead at first");
            rig.mouse_move(100.0, -50.0, false);
            let f = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world).forward;
            assert!(f[0] > 0.3 && f[1] > 0.1, "view {view}: right and up, {f:?}");
            for _ in 0..200 {
                rig.frame(&truck(), ViewKeys::default(), 0.0, 0.05, &world);
            }
            let back = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world).forward;
            assert!(back[2] > 0.99, "view {view}: eased back, {back:?}");
        }
    }

    /// Each view's tilt and wheel zoom are kept for the next races (race.js `keptTilt`, `cameraZoom`).
    #[test]
    fn each_views_tilt_and_zoom_are_kept() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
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
    fn camera_zoom_works_with_buttons_and_wheel_and_recenters() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let mut rig = CameraRig::new(RigSettings::default(), Some(14));
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        for _ in 0..10 {
            rig.frame(&truck(), ViewKeys { zoom_in: true, ..Default::default() }, 0.0, 0.1, &world);
        }
        assert!((rig.look.zoom(14) - 0.5).abs() < 1e-8);
        rig.wheel(100.0);
        assert!(rig.look.zoom(14) > 0.5);
        let zoom = rig.look.zoom(14);
        rig.frame(&truck(), ViewKeys { zoom_in: true, zoom_out: true, ..Default::default() }, 0.0, 0.1, &world);
        assert_eq!(rig.look.zoom(14), zoom);
        rig.view = 0;
        let base = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        rig.wheel(-100.0);
        let near = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(near.position, base.position);
        assert!(near.fov_deg < base.fov_deg);
        for _ in 0..100 {
            rig.frame(&truck(), ViewKeys { zoom_in: true, ..Default::default() }, 0.0, 0.1, &world);
        }
        assert_eq!(rig.look.zoom(0), 0.65);
        rig.recenter_camera();
        assert_eq!(rig.look.zoom(0), 1.0);
        assert_eq!(rig.look.zoom(14), zoom);
        rig.view = 14;
        rig.recenter_camera();
        assert_eq!(rig.look.zoom(14), 1.0);
        assert!(rig.take_kept().is_some());
    }

    #[test]
    fn one_frame_key_or_dpad_tap_produces_the_new_zoom_value() {
        use crate::camera_look::{normal_zoom_text, ZoomReadout};
        use crate::input::{keyboard::KeyboardInput, pad_bindings::{merge_pad_bindings, pad, pad_held}};
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        for (code, button, action, closer) in [
            ("NumpadMultiply", pad::RIGHT, "zoomIn", true),
            ("NumpadDivide", pad::LEFT, "zoomOut", false),
        ] {
            for keyboard in [true, false] {
                let mut rig = CameraRig::new(RigSettings::default(), Some(14));
                let mut keys = KeyboardInput::new(None);
                let mut pressed = vec![false; 17];
                if keyboard { keys.key_down(code, false, false); } else { pressed[button] = true; }
                let pad_bindings = merge_pad_bindings(None);
                let held = keys.held(action) || pad_held(&pressed, pad_bindings.buttons(action));
                assert!(held);
                rig.frame(&truck(), ViewKeys { zoom_in: held && closer, zoom_out: held && !closer, ..Default::default() }, 0.0, 1.0 / 60.0, &world);
                let scale = rig.look.zoom(14);
                assert!(if closer { scale < 1.0 } else { scale > 1.0 });
                let mut readout = ZoomReadout::default();
                let expected = normal_zoom_text(14, scale).unwrap();
                readout.show(expected.clone(), 1.0);
                keys.key_up(code);
                pressed[button] = false;
                rig.frame(&truck(), ViewKeys::default(), 0.0, 1.0 / 60.0, &world);
                assert_eq!(rig.look.zoom(14), scale);
                assert_eq!(readout.visible(1.1), Some(expected.as_str()));
            }
        }
    }

    /// Look Back on a chase view is held, as in the cockpit: straight back while held, as before once let go, and
    /// nothing kept for the next race (user 2026-12-17).
    #[test]
    fn look_back_on_a_chase_view_is_held_not_kept() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        // The race's keys (`race_direction_controls`), Look Back held by default (#25's momentary option).
        let idle = ViewKeys { race_direction_controls: true, ..Default::default() };
        for view in [1u32, 2] {
            let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(view));
            assert!(camera_mode(rig.view).is_some_and(|m| m.dist > 0.0), "a chase view: {view}");
            let ahead = rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert!(ahead.forward[2] > 0.5, "view {view} faces the way the truck does: {:?}", ahead.forward);
            let back = rig.frame(&truck(), ViewKeys { look_back: true, ..idle }, 0.0, 0.016, &world);
            assert!(back.forward[2] < -0.5, "view {view} held back looks back: {:?}", back.forward);
            let again = rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert!(again.forward[2] > 0.5, "view {view} let go faces ahead again: {:?}", again.forward);
            assert!(!rig.kept_turns().contains_key(&view), "nothing kept: {:?}", rig.kept_turns());
        }
        // A view turned to the side looks straight back while held, and to its side again once let go.
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(2));
        rig.keep_turns(BTreeMap::from([(2, std::f64::consts::FRAC_PI_2)]));
        let side = rig.frame(&truck(), idle, 0.0, 0.016, &world);
        assert!(side.forward[2].abs() < 0.5, "turned to the side: {:?}", side.forward);
        let back = rig.frame(&truck(), ViewKeys { look_back: true, ..idle }, 0.0, 0.016, &world);
        assert!(back.forward[2] < -0.5, "straight back from a side view: {:?}", back.forward);
        let side_again = rig.frame(&truck(), idle, 0.0, 0.016, &world);
        assert!((side_again.forward[0] - side.forward[0]).abs() < 1e-6 && (side_again.forward[2] - side.forward[2]).abs() < 1e-6, "{side:?} {side_again:?}");
    }

    #[test]
    fn momentary_external_look_back_preserves_mouse_and_stick_pan() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let idle = ViewKeys { race_direction_controls: true, ..Default::default() };
        for hold in [false, true] {
            let mut settings = RigSettings { camera_system: "mtm2".into(), ..Default::default() };
            settings.look.hold = hold;
            let mut rig = CameraRig::new(settings, Some(2));
            rig.frame(&truck(), idle, 0.0, 0.016, &world);
            rig.frame_with_pad_turn(&truck(), idle, 0.4, 0.6, 0.2, &world);
            rig.mouse_move(80.0, -25.0, false);
            rig.frame(&truck(), idle, 0.0, 0.016, &world);
            let orbit = (rig.heading_by, rig.pitch_by, rig.look.mouse_yaw(), rig.look.pitch());
            assert!(orbit.0.abs() > 1e-6 && orbit.2.abs() > 1e-6);
            let rear = ViewKeys { look_back: true, ..idle };
            // Longer than the normal mouse recenter delay, with stick/mouse input while held.
            for _ in 0..50 {
                rig.frame_with_pad_turn(&truck(), rear, 1.0, -1.0, 0.1, &world);
                rig.mouse_move(20.0, 10.0, false);
            }
            rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert_eq!((rig.heading_by, rig.pitch_by, rig.look.mouse_yaw(), rig.look.pitch()), orbit);
            if !hold {
                // Ordinary automatic recenter resumes after the momentary view.
                for _ in 0..50 { rig.frame(&truck(), idle, 0.0, 0.1, &world); }
                assert!(rig.look.mouse_yaw().abs() < orbit.2.abs());
            }
        }
    }

    #[test]
    fn the_cockpit_looks_along_the_body_and_turns_the_head() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(0));
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let v = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(v.position, [100.0, 14.0, 101.0]);
        assert_eq!(v.forward, [0.0, 0.0, 1.0]);
        let right = rig.frame(&truck(), ViewKeys { view_right: true, ..Default::default() }, 0.0, 0.1, &world);
        assert!(right.forward[0] > 0.0);
        let up = rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.25, &world);
        assert!(up.forward[1] > 0.0 && up.forward[2] > 0.0, "Camera Up is not the forward/back shortcut");
        let down = rig.frame(&truck(), ViewKeys { camera_down: true, ..Default::default() }, 0.0, 0.25, &world);
        assert!(down.forward[1] < 0.0 && down.forward[2] > 0.0, "Camera Down does not look backwards");
        let back = rig.frame_with_pad_turn(&truck(), ViewKeys { look_back: true, ..Default::default() }, 1.0, 1.0, 0.016, &world);
        assert!(back.forward[2] < -0.999999);
        assert_eq!(rig.cockpit_panel_turn(), 0x8000);
        let released = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert_eq!(released.forward, [0.0, 0.0, 1.0]);
        let half = rig.frame_with_pad_turn(&truck(), ViewKeys::default(), 0.0, 0.5, 0.25, &world);
        let held = rig.frame_with_pad_turn(&truck(), ViewKeys::default(), 0.0, 0.5, 0.25, &world);
        assert_eq!(half, held);
        let front = rig.frame_with_pad_turn(&truck(), ViewKeys { look_forward: true, ..Default::default() }, 0.0, 0.5, 0.016, &world);
        assert_eq!(front.forward, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn the_chase_view_looks_at_the_truck_and_tilts_with_the_keys() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(2));
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let v = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert!(v.position[2] < 100.0 && v.forward[2] > 0.0);
        let up = rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.5, &world);
        assert!(up.position[1] > v.position[1]);
        rig.step_truck(-1, 8);
        assert_eq!(rig.target, 7);
    }

    #[test]
    fn keyboard_and_analog_vertical_camera_input_work_independently() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(2));
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.1, &world);
        assert!(rig.pitch_by > 0.0, "ordinary camera keys work");
        let pitch = rig.pitch_by;
        rig.frame(&truck(), ViewKeys::default(), -1.0, 0.1, &world);
        assert!(rig.pitch_by < pitch, "ordinary gamepad tilt works");
        rig.view = 0;
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        let up = rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.1, &world);
        assert!(up.forward[1] > 0.0, "cockpit tilt is restored too");
    }

    #[test]
    fn gameplay_look_back_modes_are_independent() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let idle = ViewKeys { race_direction_controls: true, ..Default::default() };
        let held = ViewKeys { look_back: true, ..idle };
        let front_held = ViewKeys { look_forward: true, ..idle };
        for (cockpit_hold, outside_hold) in [(true, true), (true, false), (false, true), (false, false)] {
            let settings = RigSettings {
                camera_system: "mtm2".into(),
                momentary_cockpit_look_back: cockpit_hold,
                momentary_external_look_back: outside_hold,
                ..Default::default()
            };
            let mut rig = CameraRig::new(settings, Some(0));
            // An input before the first frame must survive view initialization.
            rig.press_direction(true);
            let back = rig.frame(&truck(), held, 0.0, 0.016, &world);
            assert!(back.forward[2] < -0.99);
            let released = rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert_eq!(released.forward[2] > 0.99, cockpit_hold);
            rig.press_direction(false);
            assert!(rig.frame(&truck(), front_held, 0.0, 0.016, &world).forward[2] > 0.99);

            rig.view = 5;
            rig.press_direction(false);
            let front = rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert!(front.position[2] < truck().pos[2]);
            rig.press_direction(true);
            let back = rig.frame(&truck(), held, 0.0, 0.016, &world);
            assert!(back.position[2] > truck().pos[2]);
            let kept_front = -angle(camera_mode(5).unwrap().offset);
            if outside_hold {
                // The temporary rear-view angle must not contaminate the saved orbit.
                assert_eq!(rig.kept_turns().get(&5).copied(), Some(kept_front));
                assert!(rig.temporary_external_back);
            }
            let released = rig.frame(&truck(), idle, 0.0, 0.016, &world);
            assert_eq!(released.position[2] < truck().pos[2], outside_hold);
            assert!(!rig.temporary_external_back);
            rig.press_direction(false);
            let front = rig.frame(&truck(), front_held, 0.0, 0.016, &world);
            assert!(front.position[2] < truck().pos[2]);
        }
    }

    #[test]
    fn hood_uses_the_external_look_back_preference() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let idle = ViewKeys { race_direction_controls: true, ..Default::default() };
        let held = ViewKeys { look_back: true, ..idle };
        for momentary in [true, false] {
            let mut rig = CameraRig::new(RigSettings { momentary_external_look_back: momentary, ..Default::default() }, Some(2));
            rig.view = HOOD_MODE.id;
            assert!(rig.frame(&truck(), idle, 0.0, 0.016, &world).forward[2] > 0.99);
            rig.press_direction(true);
            assert!(rig.frame(&truck(), held, 0.0, 0.016, &world).forward[2] < -0.99);
            assert_eq!(rig.frame(&truck(), idle, 0.0, 0.016, &world).forward[2] > 0.99, momentary);
            rig.press_direction(false);
            assert!(rig.frame(&truck(), idle, 0.0, 0.016, &world).forward[2] > 0.99);
        }
    }

    #[test]
    fn momentary_external_view_releases_on_forward_or_camera_change() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let idle = ViewKeys { race_direction_controls: true, ..Default::default() };
        let held = ViewKeys { look_back: true, ..idle };
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(2));
        rig.frame(&truck(), held, 0.0, 0.016, &world);
        assert!(rig.temporary_external_back);
        rig.press_direction(false);
        let front = rig.frame(&truck(), ViewKeys { look_forward: true, ..held }, 0.0, 0.016, &world);
        assert!(front.position[2] < truck().pos[2]);
        rig.frame(&truck(), held, 0.0, 0.016, &world);
        assert!(rig.temporary_external_back);
        rig.view = 0;
        assert!(rig.frame(&truck(), idle, 0.0, 0.016, &world).forward[2] > 0.99);
        rig.view = 2;
        let front = rig.frame(&truck(), idle, 0.0, 0.016, &world);
        assert!(front.position[2] < truck().pos[2]);
    }

    #[test]
    fn external_direction_shortcuts_latch_and_keep_the_camera_height() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(5));
        rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        rig.frame(&truck(), ViewKeys { camera_up: true, ..Default::default() }, 0.0, 0.1, &world);
        let pitch = rig.pitch_by;
        rig.select_direction(false);
        let forward = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert!(forward.position[2] < truck().pos[2]);
        assert_eq!(rig.pitch_by, pitch);
        rig.select_direction(true);
        let backward = rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        assert!(backward.position[2] > truck().pos[2]);
        for _ in 0..120 {
            rig.frame(&truck(), ViewKeys::default(), 0.0, 0.016, &world);
        }
        assert_eq!(rig.pitch_by, pitch);
        assert_eq!(rig.heading_by, 0.0, "the front view remains facing backwards");
        rig.frame_with_pad_turn(&truck(), ViewKeys::default(), 0.0, 1.0, 0.1, &world);
        let heading = rig.heading_by;
        assert_ne!(heading, 0.0);
        rig.frame(&truck(), ViewKeys::default(), 0.0, 1.0, &world);
        assert_eq!(rig.heading_by, heading, "the external orbit stays where it was left");
        rig.recenter_camera();
        assert_eq!((rig.heading_by, rig.pitch_by), (0.0, 0.0));
    }

    /// "Inertia widens the lens" opens Z mode's Inertia view (10) as the truck speeds up, and only that view: the EVO
    /// camera system's Inertia (15) keeps its lens.
    #[test]
    fn inertia_widens_the_lens_of_z_modes_inertia_view_only() {
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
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

    #[test]
    fn an_evo_vehicle_has_the_hood_view_after_the_cockpit() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "mtm2".into(), ..Default::default() }, Some(20));
        assert_ne!(rig.view, 20, "no Hood without an Evolution vehicle");
        assert!(!rig.view_list().contains(&20));
        let head = [-1.1857, 3.14032, -0.12071];
        rig.set_hood_eyes(vec![Some(crate::cameras::evo_hood_eye(head)), None], Some(20));
        assert_eq!(rig.view, 20, "the saved Hood view comes back");
        assert_eq!(&rig.view_list()[..3], &[0, 20, 1]);
        assert_eq!(rig.view_name(), "Hood");
        let flat = |_: f64, _: f64| 0.0;
        let world = CameraWorld { deck: None, height: &flat, straights: &[], centroid: None, surfaces: None };
        let p = WatchedTruck { pos: [10.0, 0.0, 20.0], matrix: IDENTITY, yaw: 0.0, course: 0, speed: 0.0 };
        let v = rig.frame(&p, ViewKeys::default(), 0.0, 0.016, &world);
        assert!((v.position[0] - 10.0).abs() < 1e-9 && (v.position[1] - (3.14032 + 0.667)).abs() < 1e-9 && (v.position[2] - (20.0 - 0.12071 + 2.9)).abs() < 1e-9, "{:?}", v.position);
        assert_eq!(v.forward, [0.0, 0.0, 1.0]);
        rig.step_truck(1, 2);
        assert_eq!(rig.target, 0, "the Hood stays on its truck, as the cockpit does");
    }

    #[test]
    fn evo_names_the_hood_first_and_drops_it_without_one() {
        let mut rig = CameraRig::new(RigSettings { camera_system: "evo".into(), ..Default::default() }, Some(20));
        assert_eq!(rig.view, 16, "the default skips the Hood");
        assert_eq!(rig.view_list(), [0, 15, 16, 17, 18]);
        rig.set_hood_eyes(vec![Some(crate::cameras::evo_hood_eye([-1.1857, 3.14032, -0.12071]))], Some(20));
        assert_eq!(rig.view, 20);
        assert_eq!(rig.view_list(), [20, 0, 15, 16, 17, 18], "4x42.exe's order: Hood (mode 0) before the Cockpit");
    }
}
