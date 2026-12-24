//! The port's own mouse on the external cameras, ported from OpenMTM2 `src/game/camera-look.js`: moving the mouse
//! looks round the truck, the wheel zooms, and Backspace held looks back. A look eases back to the view's own after
//! `LOOK_RETURN_S` seconds without moving the mouse; the zoom stays, for each view on its own.
//! Options (Advanced, Cameras): "Free look" off leaves the mouse's movement alone, "Reverse free look" turns it the
//! other way, "Hold free look" keeps a look where it was left, "Click to look" looks only while a button is held.

use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Radians of look per pixel of mouse movement.
pub const LOOK_PER_PIXEL: f64 = 0.006;
/// How far a look may turn up or down, radians (about 70 degrees).
pub const LOOK_PITCH_MAX: f64 = 1.2;
/// Seconds without mouse movement before the look eases back, and how fast it does.
pub const LOOK_RETURN_S: f64 = 2.0;
pub const LOOK_RETURN_RATE: f64 = 3.0;
/// The zoom a wheel notch changes by, and its range (a factor on the view's distance).
pub const ZOOM_STEP: f64 = 1.1;
pub const ZOOM_MIN: f64 = 0.35;
pub const ZOOM_MAX: f64 = 4.0;
/// A narrower range in the cockpit, where zoom changes the lens rather than moving the eye.
const COCKPIT_ZOOM_MIN: f64 = 0.65;
const COCKPIT_ZOOM_MAX: f64 = 1.4;

fn zoom_limits(mode: u32) -> (f64, f64) {
    if mode == 0 { (COCKPIT_ZOOM_MIN, COCKPIT_ZOOM_MAX) } else { (ZOOM_MIN, ZOOM_MAX) }
}
/// Readout of the user's zoom multiplier, independent of the camera's base
/// lens or chase distance. The distance/lens scale shrinks when zooming in,
/// so its reciprocal is the familiar magnification (above 1x means closer).
pub fn normal_zoom_text(mode: u32, scale: f64) -> Option<String> {
    if mode == crate::cameras::HOOD_MODE.id || crate::cameras::camera_mode(mode).is_none() || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let label = if crate::cameras::camera_mode(mode).is_some_and(|m| m.dist > 0.0) { "Distance zoom" } else { "Camera zoom" };
    Some(format!("{label} {:.2}x", 1.0 / scale))
}

/// A short-lived, stable zoom readout, not an animated caption or chat line.
/// All input devices renew it immediately, including at the zoom limits.
#[derive(Debug, Clone, Default)]
pub struct ZoomReadout {
    text: String,
    until: f64,
}

impl ZoomReadout {
    pub fn show(&mut self, text: String, now: f64) {
        self.text = text;
        self.until = now + 3.0;
    }

    pub fn visible(&self, now: f64) -> Option<&str> {
        (!self.text.is_empty() && now < self.until).then_some(self.text.as_str())
    }
}

/// The key held to look back.
pub const LOOK_BACK_KEY: &str = "Backspace";

/// The look's options from the settings (`lookOptions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookOptions {
    pub enabled: bool,
    pub invert: bool,
    pub hold: bool,
    pub drag: bool,
}

impl Default for LookOptions {
    fn default() -> Self {
        LookOptions { enabled: true, invert: false, hold: false, drag: false }
    }
}

/// Whether a pointer movement looks round: always, or with "Click to look" only while a button is held.
pub fn looks_with(options: LookOptions, buttons_held: bool) -> bool {
    !options.drag || buttons_held
}

/// The zooms kept from the last games, each held to the range (`storedZooms`).
pub fn stored_zooms(stored: Option<&BTreeMap<u32, f64>>) -> BTreeMap<u32, f64> {
    stored
        .map(|s| s.iter().filter(|(_, v)| v.is_finite() && **v > 0.0).map(|(k, v)| { let (min, max) = zoom_limits(*k); (*k, v.clamp(min, max)) }).collect())
        .unwrap_or_default()
}

/// `createCameraLook`.
#[derive(Debug, Clone)]
pub struct CameraLook {
    pub options: LookOptions,
    yaw: f64,
    pitch: f64,
    idle: f64,
    back: bool,
    zooms: BTreeMap<u32, f64>,
}

impl CameraLook {
    pub fn new(options: LookOptions, saved: Option<&BTreeMap<u32, f64>>) -> CameraLook {
        CameraLook { options, yaw: 0.0, pitch: 0.0, idle: f64::INFINITY, back: false, zooms: stored_zooms(saved) }
    }

    /// The mouse moved by `dx`, `dy` pixels (right and down positive on the screen).
    pub fn move_by(&mut self, mut dx: f64, mut dy: f64) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        if !self.options.enabled {
            return;
        }
        if self.options.invert {
            dx = -dx;
            dy = -dy;
        }
        self.yaw -= dx * LOOK_PER_PIXEL;
        // Wrapped to a half turn either way, so the return is the short way round.
        self.yaw = ((self.yaw + PI * 3.0) % (PI * 2.0)) - PI;
        self.pitch = (self.pitch - dy * LOOK_PER_PIXEL).clamp(-LOOK_PITCH_MAX, LOOK_PITCH_MAX);
        self.idle = 0.0;
    }

    /// A wheel turn on view `mode`: down (positive `delta_y`) draws the camera out, up brings it in. Returns every
    /// view's zoom, to keep.
    pub fn wheel(&mut self, mode: u32, delta_y: f64) -> Option<&BTreeMap<u32, f64>> {
        if !delta_y.is_finite() || delta_y == 0.0 {
            return None;
        }
        let factor = if delta_y > 0.0 { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
        self.scale_zoom(mode, factor).then_some(&self.zooms)
    }

    /// Multiply the distance/lens factor; returns true only if the zoom actually changed.
    pub fn scale_zoom(&mut self, mode: u32, factor: f64) -> bool {
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let now = self.zoom(mode);
        let (min, max) = zoom_limits(mode);
        let next = (now * factor).clamp(min, max);
        if next == now {
            return false;
        }
        self.zooms.insert(mode, next);
        true
    }

    pub fn reset_zoom(&mut self, mode: u32) {
        self.zooms.remove(&mode);
    }

    /// Backspace down or up.
    pub fn set_back(&mut self, on: bool) {
        self.back = on;
    }

    /// Ease the look back once the mouse has rested `LOOK_RETURN_S` seconds.
    pub fn step(&mut self, dt: f64) {
        self.idle += dt;
        let o = self.options;
        if o.enabled && (o.hold || self.idle < LOOK_RETURN_S) {
            return;
        }
        let k = (LOOK_RETURN_RATE * dt).min(1.0);
        self.yaw -= self.yaw * k;
        self.pitch -= self.pitch * k;
        if self.yaw.abs() < 1e-4 {
            self.yaw = 0.0;
        }
        if self.pitch.abs() < 1e-4 {
            self.pitch = 0.0;
        }
    }

    /// The look's yaw round the truck, radians (with half a turn while looking back).
    pub fn yaw(&self) -> f64 {
        self.yaw + if self.back { PI } else { 0.0 }
    }
    pub fn pitch(&self) -> f64 {
        self.pitch
    }
    /// The mouse's own yaw, without the half turn of looking back (the cockpit and the Hood, which look back their way).
    pub fn mouse_yaw(&self) -> f64 {
        self.yaw
    }
    pub fn back(&self) -> bool {
        self.back
    }
    /// Every view's zoom the wheel changed (`onZoom`'s `zooms`), to keep for the next games.
    pub fn zooms(&self) -> &BTreeMap<u32, f64> {
        &self.zooms
    }

    /// The zoom of view `mode`, 1 until the wheel changes it.
    pub fn zoom(&self, mode: u32) -> f64 {
        self.zooms.get(&mode).copied().unwrap_or(1.0)
    }
    /// The look let go at once (a new view, a new truck); the zooms stay.
    pub fn reset(&mut self) {
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.idle = f64::INFINITY;
    }
}

/// A point to look at from `position` toward `target` (game feet), turned by `yaw` and tilted by `pitch`: the
/// BlimpCam's and RaceCam's look (`turnedTarget`).
pub fn turned_target(position: [f64; 3], target: [f64; 3], yaw: f64, pitch: f64) -> [f64; 3] {
    let d = [target[0] - position[0], target[1] - position[1], target[2] - position[2]];
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let length = if length == 0.0 { 1.0 } else { length };
    let heading = d[0].atan2(d[2]) + yaw;
    let up = (d[1].atan2(d[0].hypot(d[2])) + pitch).clamp(-1.5, 1.5);
    [position[0] + heading.sin() * up.cos() * length, position[1] + up.sin() * length, position[2] + heading.cos() * up.cos() * length]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cameras::{ChaseCamera, ChaseOptions, Look};

    #[test]
    fn zoom_readout_is_immediate_updates_in_place_and_expires() {
        let mut readout = ZoomReadout::default();
        assert_eq!(readout.visible(0.0), None);
        readout.show(normal_zoom_text(14, 0.95).unwrap(), 1.0);
        assert_eq!(readout.visible(1.0), Some("Distance zoom 1.05x"));
        assert_eq!(readout.visible(3.9), Some("Distance zoom 1.05x"));
        readout.show(normal_zoom_text(14, 0.5).unwrap(), 3.9);
        assert_eq!(readout.visible(3.9), Some("Distance zoom 2.00x"));
        readout.show("FOV Zoom 1x".into(), 4.0);
        assert_eq!(readout.visible(4.0), Some("FOV Zoom 1x"));
        assert_eq!(readout.visible(6.99), Some("FOV Zoom 1x"));
        assert_eq!(readout.visible(7.0), None);
        assert_eq!(normal_zoom_text(0, 1.4).as_deref(), Some("Camera zoom 0.71x"));
        assert_eq!(normal_zoom_text(crate::cameras::HOOD_MODE.id, 1.0), None);
    }

    // tests/cameras.test.mjs "the mouse look"
    #[test]
    fn the_mouse_look() {
        let mut look = CameraLook::new(LookOptions::default(), None);
        look.move_by(100.0, 0.0);
        assert!(look.yaw() < 0.0);
        look.wheel(1, 1.0);
        assert!(look.zoom(1) > 1.0 && look.zoom(2) == 1.0);
        look.step(LOOK_RETURN_S - 0.1);
        assert!(look.yaw() < -0.5, "still looking");
        for _ in 0..200 {
            look.step(0.05);
        }
        assert_eq!(look.yaw(), 0.0);
        assert!(look.zoom(1) > 1.0);
        look.set_back(true);
        assert!((look.yaw() - PI).abs() < 1e-9);
        let flat = |_: f64, _: f64| 0.0;
        let behind = ChaseCamera::new().update(1, [0.0, 5.0, 0.0], 0.0, &flat, 0.016, &ChaseOptions::default()).unwrap().position;
        let front = ChaseCamera::new()
            .update(1, [0.0, 5.0, 0.0], 0.0, &flat, 0.016, &ChaseOptions { look: Some(Look { yaw: PI, pitch: 0.0 }), ..Default::default() })
            .unwrap()
            .position;
        assert!(behind[2] < 0.0 && front[2] > 0.0);
        let t = turned_target([0.0; 3], [0.0, 0.0, 10.0], PI / 2.0, 0.0);
        assert!((t[0] - 10.0).abs() < 1e-9 && t[2].abs() < 1e-9);
    }

    #[test]
    fn free_look_options() {
        assert_eq!(LookOptions::default(), LookOptions { enabled: true, invert: false, hold: false, drag: false });
        let mut off = CameraLook::new(LookOptions { enabled: false, ..Default::default() }, None);
        off.move_by(100.0, 0.0);
        assert_eq!(off.yaw(), 0.0);
        off.wheel(1, 1.0);
        assert!(off.zoom(1) > 1.0);
        let mut plain = CameraLook::new(LookOptions::default(), None);
        let mut reversed = CameraLook::new(LookOptions { invert: true, ..Default::default() }, None);
        plain.move_by(50.0, 20.0);
        reversed.move_by(50.0, 20.0);
        assert!((plain.yaw() + reversed.yaw()).abs() < 1e-12 && (plain.pitch() + reversed.pitch()).abs() < 1e-12);
        let mut held = CameraLook::new(LookOptions { hold: true, ..Default::default() }, None);
        held.move_by(80.0, 0.0);
        let yaw = held.yaw();
        let mut t = 0.0;
        while t < LOOK_RETURN_S + 3.0 {
            held.step(0.1);
            t += 0.1;
        }
        assert_eq!(held.yaw(), yaw);
    }

    // tests/camera-controls.test.mjs
    #[test]
    fn click_to_look() {
        assert!(looks_with(LookOptions::default(), false));
        assert!(!looks_with(LookOptions { drag: true, ..Default::default() }, false));
        assert!(looks_with(LookOptions { drag: true, ..Default::default() }, true));
    }
}
