//! The fly camera as a screen uses it, ported from the non-DOM state of OpenMTM2 `src/ui/fly-controller.js`
//! (`createFlyController`): the keys and the mouse (input/fly_controls.rs) driving the camera (fly_camera.rs), the
//! control scheme and its change with C, following the course with T, the list of keys the O key shows, and the pose
//! `apply(camera)` gives. The fly-by screen flies with it throughout; a race watched in spectator mode switches it on
//! and off.
//!
//! The app feeds it the window's events (`key_down`, `key_up`, `mouse_down`, `mouse_move`, `mouse_up`, `wheel`,
//! `blur`), calls `step(dt)` each frame and places its camera at `view()`. It tells the controller when the keys are
//! not its to take (`set_blocked`). Departures from the JS, which are the browser's: the DOM panel is not ported (the
//! list's title and lines are returned for the app to draw), the controller does not write the settings (a scheme
//! change returns the new scheme for the app to store as `Settings::fly_controls`), and captions are returned rather
//! than said through a callback.

use crate::camera_rig::CameraView;
use crate::cameras::Straight;
use crate::fly_camera::{fly_forward, next_fly_scheme, step_fly_camera, CourseTour, FlyCamera, FlyInput};
use crate::input::fly_controls::{fly_help, fly_input, fly_key_codes, fly_key_lines, fly_uses_mouse};
use crate::settings::FlyControls;
use crate::strings::Strings;
use std::collections::HashSet;

/// The keys the controller takes for itself whatever the scheme: the scheme, following the course (T, the tour: F is
/// Hellbender's turbo), the list.
pub const FLY_SCHEME_KEY: &str = "KeyC";
pub const FLY_FOLLOW_KEY: &str = "KeyT";
pub const FLY_LIST_KEY: &str = "KeyO";

/// The list of keys' font scale, device pixels per font pixel, for a view `device_height` device pixels tall: a step
/// per 1080 device pixels, never under one. The timing board takes a step per 720, so the long list is drawn no larger
/// than the board and smaller on most screens.
pub fn list_font_scale(device_height: f64) -> u32 {
    (device_height / 1080.0).round().max(1.0) as u32
}

/// A line for the caption and how long it stays, seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Caption {
    pub text: String,
    pub seconds: f64,
}

/// What a key going down did.
#[derive(Debug, Clone, PartialEq)]
pub enum FlyKeyOutcome {
    /// Not the controller's: the app's own keys may act on it.
    Ignored,
    /// A key of the scheme, now held (the browser's `preventDefault`).
    Held,
    /// C: the scheme changed. The app stores it as `Settings::fly_controls` and shows the caption.
    Scheme(FlyControls, Caption),
    /// T: following the course started or stopped (or the track has none); the caption says which.
    Following(Caption),
    /// O: the list of keys was shown or hidden.
    ListToggled,
    /// O, when the app takes the list key for itself (`FlyControllerOptions::own_list_key`: a watched race cycles the
    /// lap and clock with it).
    ListKey,
}

/// How a controller is made.
#[derive(Debug, Clone)]
pub struct FlyControllerOptions {
    /// The track's course, to follow.
    pub course: Vec<Straight>,
    /// A one-way course.
    pub course_open: bool,
    /// The saved scheme (`Settings::fly_controls`).
    pub scheme: FlyControls,
    /// The view's field of view at zoom 1, degrees.
    pub base_fov: f64,
    /// The size of the world, which wraps, ft.
    pub world_ft: f64,
    /// The O key is the app's (`onListKey`).
    pub own_list_key: bool,
    pub strings: Strings,
}

impl Default for FlyControllerOptions {
    fn default() -> Self {
        FlyControllerOptions {
            course: Vec::new(),
            course_open: false,
            scheme: FlyControls::Traxx,
            base_fov: 60.0,
            world_ft: 8192.0,
            own_list_key: false,
            strings: Strings::default(),
        }
    }
}

/// `createFlyController`'s state.
#[derive(Debug, Clone)]
pub struct FlyController {
    fly: FlyCamera,
    tour: Option<CourseTour>,
    scheme: FlyControls,
    enabled: bool,
    blocked: bool,
    following: bool,
    list_shown: bool,
    look_x: f64,
    look_y: f64,
    zoom_steps: f64,
    dragging: bool,
    last_mouse: (f64, f64),
    held: HashSet<String>,
    base_fov: f64,
    world_ft: f64,
    own_list_key: bool,
    t: Strings,
}

impl FlyController {
    /// A new message table (the language changed while it flies).
    pub fn set_strings(&mut self, strings: Strings) {
        self.t = strings;
    }

    pub fn new(o: FlyControllerOptions) -> FlyController {
        FlyController {
            fly: FlyCamera::default(),
            tour: CourseTour::new(&o.course, o.course_open),
            scheme: o.scheme,
            enabled: false,
            blocked: false,
            following: false,
            list_shown: false,
            look_x: 0.0,
            look_y: 0.0,
            zoom_steps: 0.0,
            dragging: false,
            last_mouse: (0.0, 0.0),
            held: HashSet::new(),
            base_fov: o.base_fov,
            world_ft: o.world_ft,
            own_list_key: o.own_list_key,
            t: o.strings,
        }
    }

    /// The fly camera itself.
    pub fn camera(&self) -> &FlyCamera {
        &self.fly
    }
    pub fn camera_mut(&mut self) -> &mut FlyCamera {
        &mut self.fly
    }
    pub fn scheme(&self) -> FlyControls {
        self.scheme
    }
    pub fn enabled(&self) -> bool {
        self.enabled
    }
    pub fn following(&self) -> bool {
        self.following
    }
    pub fn has_course(&self) -> bool {
        self.tour.is_some()
    }
    /// The tour along the course, if the track has one.
    pub fn tour(&self) -> Option<&CourseTour> {
        self.tour.as_ref()
    }
    /// Whether the list of keys is shown.
    pub fn list_shown(&self) -> bool {
        self.list_shown
    }
    pub fn show_list(&mut self, on: bool) {
        self.list_shown = on;
    }
    /// Whether the keys are someone else's now (a pause, the console).
    pub fn set_blocked(&mut self, blocked: bool) {
        self.blocked = blocked;
    }
    /// The keys held now.
    pub fn held(&self) -> &HashSet<String> {
        &self.held
    }

    /// The caption naming the scheme and how it is flown.
    pub fn announce(&self) -> Caption {
        Caption { text: format!("{}. {}. {}", self.scheme.label(), self.t.tr(fly_help(self.scheme)), self.t.tr("O: keys")), seconds: 5.0 }
    }

    /// Fly with `next`: nothing is held after the change. Returns the caption; the app stores the scheme.
    pub fn set_scheme(&mut self, next: FlyControls) -> Caption {
        self.scheme = next;
        self.held.clear();
        self.announce()
    }

    /// Follow the course, or fly free. Returns whether it follows now, and the caption.
    pub fn set_following(&mut self, on: bool) -> (bool, Caption) {
        if !on {
            self.following = false;
            return (false, Caption { text: self.t.tr("Flying free"), seconds: 4.0 });
        }
        let Some(tour) = self.tour.as_mut() else {
            return (false, Caption { text: self.t.tr("This track has no course to follow"), seconds: 3.0 });
        };
        self.following = true;
        tour.start_near(self.fly.pos[0], self.fly.pos[2]);
        (true, Caption { text: self.t.tr("Following the course. Up and Down change the speed, T stops"), seconds: 4.0 })
    }

    /// Take the keys and the mouse, or give them back. Switched off, nothing is held and the list is put away.
    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        if !on {
            self.held.clear();
            self.dragging = false;
            self.list_shown = false;
        }
    }

    /// Put the camera at `pos` (game feet), looking along `yaw` and `pitch` (None keeps the camera's).
    pub fn place(&mut self, pos: [f64; 3], yaw: Option<f64>, pitch: Option<f64>) {
        self.fly.pos = pos;
        self.fly.yaw = yaw.unwrap_or(self.fly.yaw);
        self.fly.pitch = pitch.unwrap_or(self.fly.pitch);
        self.fly.roll = 0.0;
        if self.following {
            if let Some(tour) = self.tour.as_mut() {
                tour.start_near(pos[0], pos[2]);
            }
        }
    }

    /// Let go of every key (a pause began).
    pub fn release(&mut self) {
        self.held.clear();
        self.dragging = false;
    }

    /// A key went down (`code` a KeyboardEvent.code). `combination`: Ctrl, Alt or Cmd is held with it.
    pub fn key_down(&mut self, code: &str, repeat: bool, combination: bool) -> FlyKeyOutcome {
        if !self.enabled || self.blocked || combination {
            return FlyKeyOutcome::Ignored;
        }
        let mine = code == FLY_SCHEME_KEY || code == FLY_FOLLOW_KEY || code == FLY_LIST_KEY;
        if mine && !repeat {
            return match code {
                FLY_SCHEME_KEY => {
                    let next = next_fly_scheme(self.scheme);
                    FlyKeyOutcome::Scheme(next, self.set_scheme(next))
                }
                FLY_FOLLOW_KEY => FlyKeyOutcome::Following(self.set_following(!self.following).1),
                _ if self.own_list_key => FlyKeyOutcome::ListKey,
                _ => {
                    self.list_shown = !self.list_shown;
                    FlyKeyOutcome::ListToggled
                }
            };
        }
        if fly_key_codes(self.scheme).contains(code) {
            self.held.insert(code.to_string());
            return FlyKeyOutcome::Held;
        }
        FlyKeyOutcome::Ignored
    }

    pub fn key_up(&mut self, code: &str) {
        self.held.remove(code);
    }

    /// The window lost the focus.
    pub fn blur(&mut self) {
        self.release();
    }

    /// A mouse button went down over the view at (x, y) pixels; the left one (0) drags the look in a scheme with the mouse.
    pub fn mouse_down(&mut self, button: u32, x: f64, y: f64) {
        if self.enabled && button == 0 && fly_uses_mouse(self.scheme) && !self.blocked {
            self.dragging = true;
            self.last_mouse = (x, y);
        }
    }

    pub fn mouse_move(&mut self, x: f64, y: f64) {
        if !self.dragging {
            return;
        }
        self.look_x += x - self.last_mouse.0;
        self.look_y += y - self.last_mouse.1;
        self.last_mouse = (x, y);
    }

    pub fn mouse_up(&mut self) {
        self.dragging = false;
    }

    /// The wheel turned (`delta_y` as the browser's, positive scrolling down). Scrolling down (toward the player) zooms
    /// out, as in JSTrackViewer. Returns whether the controller took it.
    pub fn wheel(&mut self, delta_y: f64) -> bool {
        if !(self.enabled && fly_uses_mouse(self.scheme) && !self.blocked) {
            return false;
        }
        self.zoom_steps += if delta_y > 0.0 { -1.0 } else { 1.0 };
        true
    }

    /// Move the camera by `dt` seconds of what is held. `ground_at(x, z)` is the ground's height.
    pub fn step(&mut self, dt: f64, ground_at: &dyn Fn(f64, f64) -> f64) {
        if self.enabled && !self.blocked {
            let input = fly_input(self.scheme, &self.held);
            match self.tour.as_mut().filter(|_| self.following) {
                Some(tour) => tour.step(&mut self.fly, dt, &input, Some(ground_at), self.world_ft),
                None => {
                    let i = FlyInput { look_x: self.look_x, look_y: self.look_y, zoom: self.zoom_steps, ..input };
                    step_fly_camera(&mut self.fly, &i, dt, self.scheme, Some(ground_at));
                }
            }
            // The camera's place runs on without a seam; the world is drawn around it wherever it is, so flying on one
            // way comes round to the same ground for ever.
        }
        self.look_x = 0.0;
        self.look_y = 0.0;
        self.zoom_steps = 0.0;
    }

    /// Where the camera is and which way it looks, in the game frame (`apply`): up is rolled about the look by the
    /// craft's bank, and the field of view narrows with the zoom.
    pub fn view(&self) -> CameraView {
        let f = fly_forward(&self.fly);
        // Right of the look, level: up x forward.
        let r_len = f[2].hypot(f[0]);
        let right = [f[2] / r_len, 0.0, -f[0] / r_len];
        let up0 = [f[1] * right[2] - f[2] * right[1], f[2] * right[0] - f[0] * right[2], f[0] * right[1] - f[1] * right[0]];
        let (s, c) = self.fly.roll.sin_cos();
        let up = [up0[0] * c + right[0] * s, up0[1] * c + right[1] * s, up0[2] * c + right[2] * s];
        let fov_deg = 2.0 * ((self.base_fov.to_radians() / 2.0).tan() / self.fly.zoom).atan().to_degrees();
        CameraView { position: self.fly.pos, forward: f, up, fov_deg }
    }

    /// The list's title: the scheme, and whether it follows the course.
    pub fn list_title(&self) -> String {
        let name = self.scheme.label();
        if self.following {
            self.t.t("<<1>>, following the course", &[name])
        } else {
            name.to_string()
        }
    }

    /// The list's lines (`flyKeyLines`), "Up: forward": the key before the first ": ", what it does after.
    pub fn key_lines(&self) -> Vec<String> {
        fly_key_lines(self.scheme, self.following, self.tour.is_some(), &self.t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fly_camera::{GROUND_CLEARANCE_FT, MOUSE_YAW_RAD, TRAXX_MOVE_FT_S, ZOOM_STEP};

    fn flat(_: f64, _: f64) -> f64 {
        0.0
    }
    fn square() -> Vec<Straight> {
        let seg = |a: [f64; 2], b: [f64; 2]| Straight { start_ft: [a[0], 0.0, a[1]], end_ft: [b[0], 0.0, b[1]] };
        vec![seg([0.0, 0.0], [0.0, 1000.0]), seg([0.0, 1000.0], [1000.0, 1000.0]), seg([1000.0, 1000.0], [1000.0, 0.0]), seg([1000.0, 0.0], [0.0, 0.0])]
    }
    fn on() -> FlyController {
        let mut c = FlyController::new(FlyControllerOptions { course: square(), ..Default::default() });
        c.set_enabled(true);
        c
    }

    #[test]
    fn the_list_of_keys_is_drawn_at_a_whole_number_of_device_pixels_per_font_pixel() {
        for h in [480.0, 720.0, 900.0, 1080.0, 1440.0, 1600.0, 1800.0, 2160.0, 2880.0] {
            assert!(list_font_scale(h) >= 1);
        }
        assert_eq!(list_font_scale(1080.0), 1);
        assert_eq!(list_font_scale(1800.0), 2);
        assert_eq!(list_font_scale(2160.0), 2);
    }

    #[test]
    fn keys_are_taken_only_when_enabled_and_not_blocked() {
        let mut c = FlyController::new(FlyControllerOptions::default());
        assert_eq!(c.key_down("ArrowUp", false, false), FlyKeyOutcome::Ignored);
        c.set_enabled(true);
        assert_eq!(c.key_down("ArrowUp", false, false), FlyKeyOutcome::Held);
        assert_eq!(c.key_down("KeyQ", false, false), FlyKeyOutcome::Ignored);
        assert_eq!(c.key_down("KeyA", false, true), FlyKeyOutcome::Ignored, "a combination");
        c.step(0.5, &flat);
        assert!((c.camera().pos[2] - TRAXX_MOVE_FT_S * 0.5).abs() < 1e-9);
        assert!((c.camera().pos[1] - GROUND_CLEARANCE_FT).abs() < 1e-9);
        c.set_blocked(true);
        let z = c.camera().pos[2];
        c.step(0.5, &flat);
        assert_eq!(c.camera().pos[2], z);
        c.set_blocked(false);
        c.key_up("ArrowUp");
        assert!(c.held().is_empty());
        c.key_down("ArrowUp", false, false);
        c.set_enabled(false);
        assert!(c.held().is_empty());
    }

    #[test]
    fn c_changes_the_scheme_and_lets_go_of_the_keys() {
        let mut c = on();
        c.key_down("ArrowUp", false, false);
        match c.key_down("KeyC", false, false) {
            FlyKeyOutcome::Scheme(s, cap) => {
                assert_eq!(s, FlyControls::Tv);
                assert_eq!(cap.seconds, 5.0);
                assert!(cap.text.starts_with("Terminal Velocity. Arrows steer"));
                assert!(cap.text.ends_with("O: keys"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(c.scheme(), FlyControls::Tv);
        assert!(c.held().is_empty());
        assert_eq!(c.key_down("KeyC", true, false), FlyKeyOutcome::Ignored, "a repeat");
        assert_eq!(c.key_down("Home", false, false), FlyKeyOutcome::Held);
    }

    #[test]
    fn t_follows_the_course_and_o_shows_the_list() {
        let mut c = on();
        c.place([990.0, 50.0, 400.0], None, None);
        match c.key_down("KeyT", false, false) {
            FlyKeyOutcome::Following(cap) => assert!(cap.text.starts_with("Following the course")),
            other => panic!("{other:?}"),
        }
        assert!(c.following());
        assert!((c.tour().unwrap().at - 2600.0).abs() <= 16.0);
        assert_eq!(c.list_title(), "Traxx, following the course");
        assert!(c.key_lines().iter().any(|l| l == "T: stop following the course"));
        c.step(1.0 / 60.0, &flat);
        assert!(c.tour().unwrap().at > 2600.0 - 16.0);
        assert_eq!(c.key_down("KeyT", false, false), FlyKeyOutcome::Following(Caption { text: "Flying free".into(), seconds: 4.0 }));
        assert!(!c.following());
        assert_eq!(c.key_down("KeyO", false, false), FlyKeyOutcome::ListToggled);
        assert!(c.list_shown());
        c.set_enabled(false);
        assert!(!c.list_shown());

        let mut none = FlyController::new(FlyControllerOptions { own_list_key: true, ..Default::default() });
        none.set_enabled(true);
        let (following, cap) = none.set_following(true);
        assert!(!following && !none.following());
        assert_eq!(cap.text, "This track has no course to follow");
        assert_eq!(none.key_down("KeyO", false, false), FlyKeyOutcome::ListKey);
        assert!(!none.list_shown());
        assert!(!none.key_lines().iter().any(|l| l.contains("the course")));
    }

    #[test]
    fn the_mouse_drags_the_look_and_the_wheel_zooms_in_traxx_only() {
        let mut c = on();
        c.mouse_down(0, 100.0, 100.0);
        c.mouse_move(110.0, 100.0);
        c.mouse_up();
        c.mouse_move(500.0, 100.0);
        assert!(c.wheel(-120.0));
        c.step(0.0, &flat);
        assert!((c.camera().yaw - 10.0 * MOUSE_YAW_RAD).abs() < 1e-12);
        assert!((c.camera().zoom - ZOOM_STEP).abs() < 1e-12);
        // The look and the zoom are used once.
        c.step(0.0, &flat);
        assert!((c.camera().zoom - ZOOM_STEP).abs() < 1e-12);
        c.set_scheme(FlyControls::Hb);
        assert!(!c.wheel(120.0));
    }

    #[test]
    fn the_view_looks_along_the_camera_rolls_up_with_the_bank_and_the_zoom_narrows_the_lens() {
        let mut c = on();
        c.place([1.0, 2.0, 3.0], Some(0.0), Some(0.0));
        let v = c.view();
        assert_eq!(v.position, [1.0, 2.0, 3.0]);
        assert!((v.forward[2] - 1.0).abs() < 1e-12 && (v.up[1] - 1.0).abs() < 1e-12);
        assert!((v.fov_deg - 60.0).abs() < 1e-9);
        c.camera_mut().roll = 0.3;
        c.camera_mut().zoom = 2.0;
        let v = c.view();
        // A bank to the right leans up toward +x.
        assert!((v.up[0] - 0.3f64.sin()).abs() < 1e-12 && (v.up[1] - 0.3f64.cos()).abs() < 1e-12);
        let expected = 2.0 * (30f64.to_radians().tan() / 2.0).atan().to_degrees();
        assert!((v.fov_deg - expected).abs() < 1e-9);
    }
}
