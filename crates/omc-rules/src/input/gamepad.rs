//! A gamepad or wheel as the game's analog joystick, ported from OpenMTM2 `src/game/input/gamepad.js`
//! (MONSTER_EXE_ANALYSIS.md section 7, mode 2): the left stick steers, RB / LB shift up and down, the D-pad's down, held,
//! is an Evolution truck's handbrake; the right stick tilts the chase camera and the D-pad's left and right zoom.
//!
//! The browser's Gamepad object becomes `PadState` (the app fills it from gilrs, axes centred to -1..1, buttons in the
//! standard mapping's numbering). The rumble's send policy is kept here; the app plays what `GamepadInput::rumble` asks.

use super::pad_bindings::{merge_pad_bindings, pad, pad_held, PadBindings};
use openphotex_sim::mtm2::JoystickInput;

const TRIGGER_LEFT: usize = 6;
const TRIGGER_RIGHT: usize = 7;
const RIGHT_STICK_X: usize = 2;
const RIGHT_STICK_Y: usize = 3;
const DEAD_ZONE: f64 = 0.12;
/// The right stick's dead zone for the camera's tilt: larger, so a thumb resting on it does not drift the camera.
const TILT_DEAD_ZONE: f64 = 0.25;
/// Deliberate stick movement for binding capture and digital actions; rotation remains proportional.
const STICK_BUTTON_THRESHOLD: f64 = 0.65;

/// A pad as the browser's Gamepad shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PadState {
    pub connected: bool,
    /// The standard mapping (a known layout with triggers at 6 and 7).
    pub standard: bool,
    /// Left x, left y, right x, right y: -1..1, down and right positive.
    pub axes: [f64; 4],
    pub pressed: Vec<bool>,
    pub values: Vec<f64>,
    /// The pad can rumble.
    pub can_rumble: bool,
    pub name: String,
    /// A steering wheel's driving (wheel.rs), in place of the sticks and triggers.
    pub wheel: Option<super::wheel::WheelSample>,
}

impl PadState {
    fn right_stick_direction(&self, input: usize) -> f64 {
        if !self.standard { return 0.0; }
        let value = match input {
            pad::RS_LEFT => -self.axes[RIGHT_STICK_X],
            pad::RS_RIGHT => self.axes[RIGHT_STICK_X],
            pad::RS_UP => -self.axes[RIGHT_STICK_Y],
            pad::RS_DOWN => self.axes[RIGHT_STICK_Y],
            _ => 0.0,
        };
        if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The physical buttons plus the four independently bindable right-stick directions.
    /// Raw buttons remain unchanged for menus, driving and quick chat.
    pub fn binding_buttons(&self) -> Vec<bool> {
        let mut pressed = self.pressed[..self.pressed.len().min(pad::RS_LEFT)].to_vec();
        pressed.resize(pad::RS_DOWN + 1, false);
        for input in pad::RS_LEFT..=pad::RS_DOWN {
            pressed[input] = self.right_stick_direction(input) >= STICK_BUTTON_THRESHOLD;
        }
        pressed.extend_from_slice(self.pressed.get(pad::EXTRA..).unwrap_or(&[]));
        pressed
    }

    pub fn without_right_stick(&self) -> Self {
        let mut p = self.clone();
        p.axes[RIGHT_STICK_X] = 0.0;
        p.axes[RIGHT_STICK_Y] = 0.0;
        p
    }

    fn value(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.0)
    }
}

/// The Gamepad dead zone option (percent, 0 to 25) as a fraction of the throw; 12 % when unset.
pub fn pad_dead_zone(percent: Option<f64>) -> f64 {
    match percent {
        Some(v) if v.is_finite() => v.clamp(0.0, 25.0) / 100.0,
        _ => DEAD_ZONE,
    }
}

/// A pad's camera input: `tilt` -1..1 (the right stick up is +1), `turn` -1..1 (right is +1), `zoom` -1, 0 or +1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PadCamera {
    pub tilt: f64,
    pub zoom: f64,
    pub turn: f64,
}

/// Camera rotation follows the assigned analog directions, not hard-coded axes.
pub fn pad_camera(pad: Option<&PadState>, bindings: &PadBindings) -> PadCamera {
    let Some(pad) = pad.filter(|p| p.standard) else { return PadCamera::default() };
    let analog = |id| bindings.buttons(id).iter().map(|&b| {
        ((pad.right_stick_direction(b) - TILT_DEAD_ZONE) / (1.0 - TILT_DEAD_ZONE)).max(0.0)
    }).fold(0.0_f64, f64::max);
    let tilt = analog("cameraUp") - analog("cameraDown");
    let turn = analog("viewRight") - analog("viewLeft");
    let pressed = pad.binding_buttons();
    let zoom = (if pad_held(&pressed, bindings.buttons("zoomIn")) { 1.0 } else { 0.0 })
        - (if pad_held(&pressed, bindings.buttons("zoomOut")) { 1.0 } else { 0.0 });
    PadCamera { tilt, zoom, turn }
}

/// The Gamepad pedals choices (`PAD_PEDALS`), the first the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PadPedals {
    #[default]
    Triggers,
    Stick,
    Both,
}

impl PadPedals {
    pub fn parse(s: &str) -> PadPedals {
        match s {
            "stick" => PadPedals::Stick,
            "both" => PadPedals::Both,
            _ => PadPedals::Triggers,
        }
    }
}

/// The pedal axis of a pad (negative is throttle) for a Gamepad pedals choice (`padPedalAxis`).
pub fn pad_pedal_axis(pad: &PadState, pedals: PadPedals) -> f64 {
    if let Some(w) = pad.wheel {
        return w.brake - w.throttle;
    }
    let stick_y = pad.axes[1];
    if !pad.standard || pedals == PadPedals::Stick {
        return stick_y;
    }
    let (throttle, brake) = (pad.value(TRIGGER_RIGHT), pad.value(TRIGGER_LEFT));
    if pedals == PadPedals::Both && throttle <= 0.0 && brake <= 0.0 {
        return stick_y;
    }
    brake - throttle
}

/// The pad to use: the first connected one in the standard mapping, else the first connected one (`choosePad`).
pub fn choose_pad(pads: &[PadState]) -> Option<usize> {
    let connected = || pads.iter().enumerate().filter(|(_, p)| p.connected);
    connected().find(|(_, p)| p.standard).or_else(|| connected().next()).map(|(i, _)| i)
}

/// A motor barely turns below about this; any level asked for is lifted over it.
const MOTOR_START: f64 = 0.12;
/// Each effect plays `EFFECT_MS` and is sent again `RESEND_MS` in when its levels hold; two sends are never closer
/// than `MIN_GAP_MS` (`RUMBLE_TIMING`).
pub const EFFECT_MS: f64 = 450.0;
pub const RESEND_MS: f64 = 300.0;
pub const MIN_GAP_MS: f64 = 120.0;
pub const LEVEL_STEP: f64 = 0.08;

/// The level sent to a motor for one asked for (0..1): 0 stays 0, anything else starts where the motor turns.
pub fn motor_level(v: f64) -> f64 {
    if v > 0.01 { MOTOR_START + (1.0 - MOTOR_START) * v.min(1.0) } else { 0.0 }
}

/// What the app is to do with the pad's motors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RumbleSend {
    /// Nothing this frame.
    Keep,
    /// Play both motors for `duration_ms`.
    Play { strong: f64, weak: f64, duration_ms: f64 },
    /// Stop them.
    Stop,
}

/// The driving input's sample (`sample()`): the joystick for the simulation and the handbrake.
#[derive(Debug, Clone, Copy)]
pub struct PadSample {
    pub joystick: JoystickInput,
    pub handbrake: bool,
    /// Extension Action.
    pub extra: bool,
}

/// `createGamepadInput`: the shift edges and the rumble's last send.
#[derive(Debug, Clone, Default)]
pub struct GamepadInput {
    up_held: bool,
    down_held: bool,
    rumbling: bool,
    sent_strong: f64,
    sent_weak: f64,
    sent_at: f64,
    /// When the last sends went, ms, for the readout.
    pub sends: Vec<f64>,
}

impl GamepadInput {
    pub fn new() -> GamepadInput {
        GamepadInput::default()
    }

    /// The joystick input for the simulation, or None with no pad.
    pub fn sample(&mut self, pad: Option<&PadState>, pedals: PadPedals, bindings: &PadBindings, dead_zone: f64) -> Option<PadSample> {
        let pad = pad?;
        let y = pad_pedal_axis(pad, pedals);
        let up = pad_held(&pad.pressed, bindings.buttons("shiftUp"));
        let down = pad_held(&pad.pressed, bindings.buttons("shiftDown"));
        // Shifts are edges, like the keys.
        let (shift_up, shift_down) = (up && !self.up_held, down && !self.down_held);
        self.up_held = up;
        self.down_held = down;
        Some(PadSample {
            joystick: JoystickInput { x: pad.wheel.map_or(pad.axes[0], |w| w.steer), y, dead_zone: Some(pad.wheel.map_or(dead_zone, |w| w.dead_zone)), shift_up, shift_down },
            handbrake: pad_held(&pad.pressed, bindings.buttons("handbrake")),
            extra: pad_held(&pad.pressed, bindings.buttons("extra")),
        })
    }

    /// The pad's camera input (`camera()`).
    pub fn camera(&self, pad: Option<&PadState>, bindings: &PadBindings) -> PadCamera {
        pad_camera(pad, bindings)
    }

    /// The pad's two motors, 0..1 (rumble.rs), or off with both 0, at `now` ms. A level is lifted to where a motor
    /// turns; an effect is sent again only when a level moves or it is about to end, and never sooner than
    /// `MIN_GAP_MS` after the last. A pad without rumble is left alone.
    pub fn rumble(&mut self, can_rumble: bool, strong: f64, weak: f64, now: f64) -> RumbleSend {
        if !can_rumble {
            return RumbleSend::Keep;
        }
        let (s, w) = (motor_level(strong), motor_level(weak));
        if s == 0.0 && w == 0.0 {
            if !self.rumbling {
                return RumbleSend::Keep;
            }
            self.rumbling = false;
            return RumbleSend::Stop;
        }
        if self.rumbling && now - self.sent_at < MIN_GAP_MS {
            return RumbleSend::Keep;
        }
        if self.rumbling && (s - self.sent_strong).abs() < LEVEL_STEP && (w - self.sent_weak).abs() < LEVEL_STEP && now - self.sent_at < RESEND_MS {
            return RumbleSend::Keep;
        }
        self.rumbling = true;
        self.sent_strong = s;
        self.sent_weak = w;
        self.sent_at = now;
        self.sends.retain(|t| now - t <= 1000.0);
        self.sends.push(now);
        RumbleSend::Play { strong: s, weak: w, duration_ms: EFFECT_MS }
    }
}

/// The default pad bindings (`mergePadBindings(null)`).
pub fn default_pad_bindings() -> PadBindings {
    merge_pad_bindings(None)
}

#[cfg(test)]
mod tests {
    use super::super::pad_bindings::{bind_pad_button, pad};
    use super::*;

    fn pad_of(standard: bool, stick_y: f64, rt: f64, lt: f64) -> PadState {
        let mut values = vec![0.0; 17];
        let mut pressed = vec![false; 17];
        values[6] = lt;
        values[7] = rt;
        pressed[6] = lt > 0.0;
        pressed[7] = rt > 0.0;
        PadState { connected: true, standard, axes: [0.0, stick_y, 0.0, 0.0], pressed, values, can_rumble: true, name: String::new(), wheel: None }
    }

    // tests/gamepad.test.mjs
    #[test]
    fn pedals_triggers_by_default() {
        assert_eq!(pad_pedal_axis(&pad_of(true, -0.6, 0.0, 0.0), PadPedals::Triggers), 0.0);
        assert_eq!(pad_pedal_axis(&pad_of(true, 0.6, 0.8, 0.0), PadPedals::Triggers), -0.8);
        assert_eq!(pad_pedal_axis(&pad_of(true, 0.0, 0.0, 0.5), PadPedals::Triggers), 0.5);
    }

    #[test]
    fn pedals_stick_and_both() {
        assert_eq!(pad_pedal_axis(&pad_of(true, -0.6, 1.0, 0.0), PadPedals::Stick), -0.6);
        assert_eq!(pad_pedal_axis(&pad_of(true, -0.6, 0.0, 0.0), PadPedals::Both), -0.6);
        assert_eq!(pad_pedal_axis(&pad_of(true, -0.6, 0.0, 0.3), PadPedals::Both), 0.3);
        assert_eq!(pad_pedal_axis(&pad_of(false, -0.7, 1.0, 0.0), PadPedals::Triggers), -0.7);
    }

    #[test]
    fn the_standard_pad_is_preferred() {
        let odd = pad_of(false, 0.4, 0.0, 0.0);
        let standard = pad_of(true, -0.5, 0.2, 0.0);
        let off = PadState::default();
        assert_eq!(choose_pad(&[off.clone(), odd.clone(), standard.clone()]), Some(2));
        assert_eq!(choose_pad(&[odd]), Some(0));
        assert_eq!(choose_pad(&[off]), None);
        let mut input = GamepadInput::new();
        let b = default_pad_bindings();
        assert_eq!(input.sample(Some(&standard), PadPedals::Triggers, &b, 0.12).unwrap().joystick.y, -0.2);
        assert_eq!(input.sample(Some(&standard), PadPedals::Stick, &b, 0.12).unwrap().joystick.y, -0.5);
        assert!(input.sample(None, PadPedals::Triggers, &b, 0.12).is_none());
    }

    #[test]
    fn the_evo_handbrake_is_the_dpad_down() {
        let mut p = pad_of(true, 0.0, 0.0, 0.0);
        p.pressed[13] = true;
        let b = default_pad_bindings();
        assert!(GamepadInput::new().sample(Some(&p), PadPedals::Triggers, &b, 0.12).unwrap().handbrake);
        assert!(!GamepadInput::new().sample(Some(&pad_of(true, 0.0, 0.0, 0.0)), PadPedals::Triggers, &b, 0.12).unwrap().handbrake);
    }

    #[test]
    fn the_shift_goes_on_the_bound_button() {
        let mut p = pad_of(true, 0.0, 0.0, 0.0);
        p.pressed[pad::A] = true;
        let saved = bind_pad_button(None, "shiftUp", pad::A);
        let b = merge_pad_bindings(Some(&saved));
        let mut input = GamepadInput::new();
        assert!(input.sample(Some(&p), PadPedals::Triggers, &b, 0.12).unwrap().joystick.shift_up);
        assert!(!input.sample(Some(&p), PadPedals::Triggers, &b, 0.12).unwrap().joystick.shift_up, "an edge");
    }

    #[test]
    fn rumble_starts_where_the_motor_turns_and_is_not_resent_every_frame() {
        assert_eq!(motor_level(0.0), 0.0);
        assert!((motor_level(0.05) - (0.12 + 0.88 * 0.05)).abs() < 1e-12);
        assert_eq!(motor_level(2.0), 1.0);
        let mut input = GamepadInput::new();
        let mut played = Vec::new();
        let mut go = |s: f64, w: f64, t: f64, played: &mut Vec<RumbleSend>| {
            let r = input.rumble(true, s, w, t);
            if r != RumbleSend::Keep {
                played.push(r);
            }
        };
        go(0.5, 0.0, 0.0, &mut played);
        go(0.51, 0.0, 16.0, &mut played);
        go(0.51, 0.0, 33.0, &mut played);
        assert_eq!(played.len(), 1);
        go(0.9, 0.0, 50.0, &mut played);
        assert_eq!(played.len(), 1);
        go(0.9, 0.0, 130.0, &mut played);
        assert_eq!(played.len(), 2);
        go(0.9, 0.0, 300.0, &mut played);
        assert_eq!(played.len(), 2);
        go(0.9, 0.0, 440.0, &mut played);
        assert_eq!(played.len(), 3);
        assert!(played.iter().all(|e| matches!(e, RumbleSend::Play { duration_ms, .. } if *duration_ms > RESEND_MS + MIN_GAP_MS)));
        go(0.0, 0.0, 450.0, &mut played);
        assert_eq!(played.last(), Some(&RumbleSend::Stop));
    }

    #[test]
    fn a_level_that_moves_every_frame_is_sent_at_most_every_min_gap() {
        let mut input = GamepadInput::new();
        let mut n = 0;
        for f in 0..60 {
            let (s, w) = if f % 2 == 1 { (0.2, 0.9) } else { (0.9, 0.2) };
            if input.rumble(true, s, w, f as f64 * (1000.0 / 60.0)) != RumbleSend::Keep {
                n += 1;
            }
        }
        assert!(n <= (1000.0 / MIN_GAP_MS).ceil() as usize, "{n} sends in a second");
    }

    #[test]
    fn the_dead_zone_option() {
        assert_eq!(pad_dead_zone(Some(12.0)), 0.12);
        assert_eq!(pad_dead_zone(Some(40.0)), 0.25);
        assert_eq!(pad_dead_zone(Some(-3.0)), 0.0);
        assert_eq!(pad_dead_zone(None), 0.12);
        let p = pad_of(true, 0.0, 0.0, 0.0);
        assert_eq!(GamepadInput::new().sample(Some(&p), PadPedals::Triggers, &default_pad_bindings(), 0.2).unwrap().joystick.dead_zone, Some(0.2));
    }

    // tests/camera-controls.test.mjs
    #[test]
    fn the_right_stick_tilts_and_the_dpad_zooms() {
        let b = default_pad_bindings();
        let cam = |rx: f64, ry: f64, left: bool, right: bool, standard: bool| {
            let mut p = pad_of(standard, 0.0, 0.0, 0.0);
            p.axes[2] = rx;
            p.axes[3] = ry;
            p.pressed[14] = left;
            p.pressed[15] = right;
            pad_camera(Some(&p), &b)
        };
        assert_eq!(cam(0.0, 0.0, false, false, true), PadCamera::default());
        assert_eq!(cam(0.0, -0.2, false, false, true).tilt, 0.0);
        assert_eq!(cam(0.0, -1.0, false, false, true).tilt, 1.0);
        assert_eq!(cam(0.0, 1.0, false, false, true).tilt, -1.0);
        assert_eq!(cam(0.0, 0.0, true, false, true).zoom, -1.0);
        assert_eq!(cam(0.0, 0.0, false, true, true).zoom, 1.0);
        assert_eq!(cam(0.0, -1.0, false, false, false), PadCamera::default());
        assert_eq!(cam(0.2, 0.0, false, false, true).turn, 0.0);
        assert_eq!(cam(1.0, 0.0, false, false, true).turn, 1.0);
        assert_eq!(cam(-1.0, 0.0, false, false, true).turn, -1.0);
        assert_eq!(cam(0.625, 0.0, false, false, true).turn, 0.5);
    }

    #[test]
    fn reassigned_and_cleared_stick_directions_are_respected() {
        let mut p = pad_of(true, 0.0, 0.0, 0.0);
        p.axes = [0.9, -0.9, 1.0, -0.8];
        let saved = bind_pad_button(None, "zoomIn", pad::RS_UP);
        let mut saved = bind_pad_button(Some(&saved), "viewLeft", pad::RS_RIGHT);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(pad_camera(Some(&p), &b), PadCamera { tilt: 0.0, turn: -1.0, zoom: 1.0 });
        assert!(p.binding_buttons()[pad::RS_UP]);
        assert!(p.binding_buttons()[pad::RS_RIGHT]);
        assert!(!p.binding_buttons()[pad::RS_LEFT]);
        assert!(!p.binding_buttons()[pad::RS_DOWN]);
        assert_eq!(pad_camera(Some(&p.without_right_stick()), &b), PadCamera::default());
        saved.insert("viewLeft".into(), vec![]);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(pad_camera(Some(&p), &b).turn, 0.0);
        assert!(!p.pressed.get(pad::RS_UP).copied().unwrap_or(false));
    }
}
