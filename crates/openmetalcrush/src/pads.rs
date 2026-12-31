//! Gamepads through gilrs, as OpenMTM2's `src/game/input/gamepad.js` reads the browser's Gamepad API: each pad's axes
//! centred to -1..1 (down and right positive, as a browser reports them) and its buttons in the standard mapping's
//! numbering, then the port's rules (omc-rules `input::gamepad`). Rumble through gilrs's force feedback.

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::ev::filter::{axis_dpad_to_button, deadzone, Jitter};
use gilrs::{Axis, Button, EventType, Filter, GamepadId, Gilrs, GilrsBuilder, MappingSource};
use omc_rules::input::gamepad::{choose_pad, PadState, RumbleSend};
use omc_rules::input::pad_bindings::pad;
use omc_rules::input::wheel::{extra_button, wheel_sample, WheelReading, WheelSample, WheelSettings};
use std::collections::{BTreeMap, HashMap};

/// A new race has no button history. Consume inputs held across a menu
/// boundary until each is released, before both bindings and direct sampling.
#[derive(Default)]
pub(crate) struct RacePadGate {
    active: bool,
    buttons: Vec<bool>,
    sticks: [bool; 2],
}

impl RacePadGate {
    pub fn sample<'a>(&mut self, raw: Option<&'a PadState>, driving: bool) -> Option<std::borrow::Cow<'a, PadState>> {
        let Some(p) = raw.filter(|_| driving) else {
            self.active = false;
            return None;
        };
        if !self.active {
            self.buttons.clone_from(&p.pressed);
            self.sticks = [true; 2];
            self.active = true;
        }
        let mut out = std::borrow::Cow::Borrowed(p);
        for (i, held) in self.buttons.iter_mut().enumerate() {
            *held &= p.pressed.get(i).copied().unwrap_or(false);
            if *held {
                out.to_mut().pressed[i] = false;
                // Analog pedal pressure remains live for standing starts.
            }
        }
        for (held, i) in self.sticks.iter_mut().zip([0, 2]) {
            *held &= p.axes[i].abs().max(p.axes[i + 1].abs()) > 0.25;
            if *held { out.to_mut().axes[i..i + 2].fill(0.0); }
        }
        Some(out)
    }
}

/// The standard mapping's buttons, by index.
const BUTTONS: [Button; 17] = [
    Button::South,
    Button::East,
    Button::West,
    Button::North,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::LeftTrigger2,
    Button::RightTrigger2,
    Button::Select,
    Button::Start,
    Button::LeftThumb,
    Button::RightThumb,
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Mode,
];

/// A button's place in the standard mapping.
fn standard_index(b: Button) -> Option<usize> {
    BUTTONS.iter().position(|&x| x == b)
}

/// Each pad's standard buttons as its events left them, by the button's name rather than its code. gilrs's own state
/// is kept by code, and a pad whose D-pad is a hat (most HID pads, the D-pad reported as two axes and turned into
/// buttons by gilrs's `axis_dpad_to_button` filter) has no code for the D-pad buttons, so `is_pressed` never saw them.
#[derive(Debug, Clone, Default, PartialEq)]
struct ButtonLog {
    pressed: [bool; 17],
    values: [f64; 17],
}

/// What one gilrs event does to a pad's buttons.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Pressed(Button),
    Released(Button),
    Value(Button, f64),
    Gone,
}

fn change_of(ev: &EventType) -> Option<Change> {
    match *ev {
        EventType::ButtonPressed(b, _) => Some(Change::Pressed(b)),
        EventType::ButtonReleased(b, _) => Some(Change::Released(b)),
        EventType::ButtonChanged(b, v, _) => Some(Change::Value(b, v as f64)),
        EventType::Disconnected => Some(Change::Gone),
        _ => None,
    }
}

impl ButtonLog {
    fn apply(&mut self, change: Change) {
        match change {
            Change::Pressed(b) => self.set(b, Some(true), None),
            Change::Released(b) => self.set(b, Some(false), None),
            Change::Value(b, v) => self.set(b, None, Some(v)),
            Change::Gone => *self = ButtonLog::default(),
        }
    }

    fn set(&mut self, b: Button, pressed: Option<bool>, value: Option<f64>) {
        let Some(i) = standard_index(b) else { return };
        if let Some(p) = pressed {
            self.pressed[i] = p;
            // A digital button's value is its state, as the browser gives it.
            if value.is_none() && !(i == 6 || i == 7) {
                self.values[i] = if p { 1.0 } else { 0.0 };
            }
        }
        if let Some(v) = value {
            self.values[i] = v;
        }
    }
}

/// Each device as a steering wheel sees it: every axis and button by its code, whatever a gamepad would call it, and
/// before gilrs's dead zone, which takes the steering and a pedal for one stick's two axes.
#[derive(Debug, Clone, Default)]
struct RawLog {
    /// Every axis heard of (-1..1), and every button's value (0..1): a mapping may call a pedal a trigger.
    axes: BTreeMap<u32, (bool, f64)>,
    /// The standard button each code presses.
    buttons: BTreeMap<u32, (Option<usize>, bool)>,
}

impl RawLog {
    fn apply(&mut self, ev: &EventType) {
        let mut press = |b: Button, code: gilrs::ev::Code, down: bool| {
            self.buttons.insert(code.into_u32(), (standard_index(b), down));
        };
        match *ev {
            EventType::ButtonPressed(b, code) => press(b, code, true),
            EventType::ButtonReleased(b, code) => press(b, code, false),
            EventType::ButtonChanged(_, v, code) => {
                self.axes.insert(code.into_u32(), (true, v as f64));
            }
            EventType::AxisChanged(_, v, code) => {
                self.axes.insert(code.into_u32(), (false, v as f64));
            }
            EventType::Disconnected => *self = RawLog::default(),
            _ => {}
        }
    }

    /// The buttons held, in the bindings' numbering, less the pedals `not` (an axis a mapping makes a trigger is a button too).
    fn pressed(&self, not: &[u32]) -> Vec<bool> {
        let mut out = vec![false; pad::EXTRA_END];
        for (code, (standard, down)) in &self.buttons {
            if let Some(i) = standard.or_else(|| extra_button(*code)).filter(|_| *down && !not.contains(code)) {
                out[i] = true;
            }
        }
        out
    }
}

pub struct Pads {
    gilrs: Option<Gilrs>,
    logs: HashMap<GamepadId, ButtonLog>,
    raw: HashMap<GamepadId, RawLog>,
    /// The steering wheel's settings (`useWheel`), as the app last had them.
    pub wheel: WheelSettings,
    effect: Option<Effect>,
    pub chosen: Option<(GamepadId, PadState)>,
}

impl Pads {
    pub fn new() -> Pads {
        // The default filters are run in `update`, after the wheel has seen each event as it came.
        let gilrs = GilrsBuilder::new().with_default_filters(false).set_update_state(false).build().ok();
        Pads { gilrs, logs: HashMap::new(), raw: HashMap::new(), wheel: WheelSettings::default(), effect: None, chosen: None }
    }

    /// Reads the pads' events and picks the one to use (`choosePad`).
    pub fn update(&mut self) {
        let Some(g) = self.gilrs.as_mut() else { return };
        let jitter = Jitter::new();
        while let Some(ev) = g.next_event() {
            self.raw.entry(ev.id).or_default().apply(&ev.event);
            // As gilrs's own `next_event` filters them.
            let Some(ev) = Some(ev).filter_ev(&axis_dpad_to_button, g).filter_ev(&jitter, g).filter_ev(&deadzone, g).filter(|e| !e.is_dropped()) else { continue };
            g.update(&ev);
            if let Some(c) = change_of(&ev.event) {
                self.logs.entry(ev.id).or_default().apply(c);
            }
        }
        let logs = &self.logs;
        let pads: Vec<(GamepadId, PadState)> = g
            .gamepads()
            .map(|(id, pad)| {
                let log = logs.get(&id);
                let (mut pressed, mut values) = (Vec::with_capacity(17), Vec::with_capacity(17));
                for (i, b) in BUTTONS.into_iter().enumerate() {
                    // gilrs's state by code, or the events by name: either pressed is pressed.
                    let v = pad.button_data(b).map(|d| d.value() as f64).unwrap_or(0.0).max(log.map_or(0.0, |l| l.values[i]));
                    pressed.push(pad.is_pressed(b) || log.is_some_and(|l| l.pressed[i]));
                    values.push(v);
                }
                let axis = |a: Axis| pad.value(a) as f64;
                let state = PadState {
                    connected: pad.is_connected(),
                    standard: pad.mapping_source() != MappingSource::None,
                    // gilrs's y is up positive; the browser's down.
                    axes: [axis(Axis::LeftStickX), -axis(Axis::LeftStickY), axis(Axis::RightStickX), -axis(Axis::RightStickY)],
                    pressed,
                    values,
                    can_rumble: pad.is_ff_supported(),
                    name: pad.name().to_string(),
                    wheel: None,
                };
                (id, state)
            })
            .collect();
        let states: Vec<PadState> = pads.iter().map(|(_, s)| s.clone()).collect();
        self.chosen = self.wheel_pad(&pads).or_else(|| choose_pad(&states).map(|i| pads[i].clone()));
    }

    /// Every axis of the connected devices, for Options to find the wheel's controls (`wheelReadings`).
    pub fn wheel_readings(&self) -> Vec<WheelReading> {
        let Some(g) = self.gilrs.as_ref() else { return Vec::new() };
        g.gamepads()
            .filter_map(|(id, p)| self.raw.get(&id).map(|raw| (p.os_name().to_string(), raw)))
            .flat_map(|(device, raw)| raw.axes.iter().map(move |(&axis, &(button, value))| WheelReading { device: device.clone(), axis, button, value }))
            .collect()
    }

    /// The steering wheel as a gamepad for the rest of the game: its device's buttons, no sticks (a wheel off its centre
    /// must not walk the menus) and `wheel`, what drives (`wheelPad`). None when it is off, not set or not connected.
    fn wheel_pad(&self, pads: &[(GamepadId, PadState)]) -> Option<(GamepadId, PadState)> {
        if !self.wheel.on {
            return None;
        }
        let g = self.gilrs.as_ref()?;
        let names: Vec<(GamepadId, String)> = g.gamepads().map(|(id, p)| (id, p.os_name().to_string())).collect();
        let connected: Vec<&str> = names.iter().map(|(_, n)| n.as_str()).collect();
        let wheel: WheelSample = wheel_sample(&self.wheel, &connected, &self.wheel_readings())?;
        let device = &self.wheel.steer.as_ref()?.device;
        let id = names.iter().find(|(_, n)| n == device)?.0;
        let own: Vec<u32> = [&self.wheel.steer, &self.wheel.throttle, &self.wheel.brake].into_iter().flatten().filter(|c| c.device == *device).map(|c| c.axis).collect();
        let mut pressed = self.raw.get(&id).map(|r| r.pressed(&own)).unwrap_or_default();
        pressed.resize(pad::EXTRA_END, false);
        let state = pads.iter().find(|(i, _)| *i == id)?.1.clone();
        // The D-pad may be a hat, whose buttons only the filtered events name.
        for i in pad::UP..=pad::RIGHT {
            pressed[i] |= state.pressed[i];
        }
        let values = pressed.iter().map(|&p| if p { 1.0 } else { 0.0 }).collect();
        Some((id, PadState { standard: true, axes: [0.0; 4], pressed, values, wheel: Some(wheel), ..state }))
    }

    pub fn pad(&self) -> Option<&PadState> {
        self.chosen.as_ref().map(|(_, s)| s)
    }

    /// Plays what the rumble's send policy asked for.
    pub fn rumble(&mut self, send: RumbleSend) {
        let (Some(g), Some((id, _))) = (self.gilrs.as_mut(), self.chosen.as_ref()) else { return };
        match send {
            RumbleSend::Keep => {}
            RumbleSend::Stop => {
                if let Some(e) = self.effect.take() {
                    let _ = e.stop();
                }
            }
            RumbleSend::Play { strong, weak, duration_ms } => {
                let replay = Replay { play_for: Ticks::from_ms(duration_ms as u32), ..Default::default() };
                let effect = EffectBuilder::new()
                    .add_effect(BaseEffect { kind: BaseEffectType::Strong { magnitude: (strong * u16::MAX as f64) as u16 }, scheduling: replay, ..Default::default() })
                    .add_effect(BaseEffect { kind: BaseEffectType::Weak { magnitude: (weak * u16::MAX as f64) as u16 }, scheduling: replay, ..Default::default() })
                    .gamepads(&[*id])
                    .finish(g);
                if let Ok(e) = effect {
                    let _ = e.play();
                    self.effect = Some(e);
                }
            }
        }
    }

    /// Options' Test rumble (`testRumble` in OpenMTM2's `game/input/gamepad.js`): the strong motor for half a second,
    /// then, a tenth of a second later, the weak one. "ok", "no gamepad" or "no rumble".
    pub fn test_rumble(&mut self) -> &'static str {
        self.update();
        let (Some(g), Some((id, state))) = (self.gilrs.as_mut(), self.chosen.as_ref()) else { return "no gamepad" };
        if !state.can_rumble {
            return "no rumble";
        }
        let first = Replay { play_for: Ticks::from_ms(500), ..Default::default() };
        let second = Replay { after: Ticks::from_ms(600), play_for: Ticks::from_ms(500), ..Default::default() };
        let effect = EffectBuilder::new()
            .add_effect(BaseEffect { kind: BaseEffectType::Strong { magnitude: u16::MAX }, scheduling: first, ..Default::default() })
            .add_effect(BaseEffect { kind: BaseEffectType::Weak { magnitude: u16::MAX }, scheduling: second, ..Default::default() })
            .gamepads(&[*id])
            .finish(g);
        match effect.and_then(|e| e.play().map(|_| e)) {
            Ok(e) => {
                self.effect = Some(e);
                "ok"
            }
            Err(_) => "no rumble",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_accept_is_never_a_dashboard_press() {
        use omc_ui::bitmap::nav::{NavPress, PadNav};
        use omc_rules::input::pad_bindings::{merge_pad_bindings, pad_key_changes};
        let bindings = merge_pad_bindings(None);
        for count in 1..=8 {
            let mut nav = PadNav::default();
            let mut gate = RacePadGate::default();
            let mut p = PadState { standard: true, connected: true, pressed: vec![false; 17], ..Default::default() };
            for i in 0..count {
                p.pressed[pad::A] = true;
                assert_eq!(nav.poll(&p.pressed, [0.0; 2], i as f64 * 100.0), vec![NavPress::Accept]);
                if i + 1 < count {
                    p.pressed[pad::A] = false;
                    nav.poll(&p.pressed, [0.0; 2], i as f64 * 100.0 + 50.0);
                }
            }
            let mut prev = vec![];
            for (frame, held) in [true, true, false, true].into_iter().enumerate() {
                p.pressed[pad::A] = held;
                let now = gate.sample(Some(&p), true).unwrap().binding_buttons();
                let changes = pad_key_changes(&bindings, &prev, &now);
                if frame == 3 {
                    assert_eq!(changes, vec![("dashboard", true)]);
                } else { assert!(changes.is_empty()); }
                prev = now;
            }
        }
    }

    #[test]
    fn resume_blocks_only_held_controls_until_release() {
        let mut gate = RacePadGate::default();
        let mut p = PadState { standard: true, pressed: vec![false; 17], ..Default::default() };
        gate.sample(Some(&p), true);
        for i in [pad::B, pad::START, pad::RB, pad::DOWN] { p.pressed[i] = true; }
        p.axes[1] = -1.0;
        assert!(gate.sample(Some(&p), false).is_none());
        let first = gate.sample(Some(&p), true).unwrap();
        assert!(!first.pressed.iter().any(|b| *b));
        assert_eq!(first.axes[1], 0.0);
        p.pressed[pad::A] = true;
        assert!(gate.sample(Some(&p), true).unwrap().pressed[pad::A]);
        p.pressed.fill(false);
        p.axes[1] = 0.0;
        gate.sample(Some(&p), true);
        p.pressed[pad::RB] = true;
        p.axes[1] = 1.0;
        assert_eq!(gate.sample(Some(&p), true).unwrap().as_ref(), &p);
    }

    #[test]
    fn buttons_take_the_standard_mapping_numbers() {
        assert_eq!(standard_index(Button::South), Some(pad::A));
        assert_eq!(standard_index(Button::North), Some(pad::Y));
        assert_eq!(standard_index(Button::LeftTrigger), Some(pad::LB));
        assert_eq!(standard_index(Button::RightTrigger2), Some(pad::RT));
        assert_eq!(standard_index(Button::Select), Some(pad::BACK));
        assert_eq!(standard_index(Button::Start), Some(pad::START));
        assert_eq!(standard_index(Button::DPadUp), Some(pad::UP));
        assert_eq!(standard_index(Button::DPadRight), Some(pad::RIGHT));
        assert_eq!(standard_index(Button::Mode), Some(pad::HOME));
        assert_eq!(standard_index(Button::Unknown), None);
    }

    // A hat D-pad: gilrs's filter turns the axis into button events whose code no mapping names.
    #[test]
    fn events_keep_the_buttons_by_name() {
        let mut log = ButtonLog::default();
        log.apply(Change::Pressed(Button::DPadDown));
        log.apply(Change::Value(Button::DPadDown, 1.0));
        log.apply(Change::Pressed(Button::Start));
        assert!(log.pressed[pad::DOWN] && log.pressed[pad::START]);
        assert_eq!(log.values[pad::START], 1.0);
        log.apply(Change::Value(Button::RightTrigger2, 0.4));
        assert_eq!(log.values[pad::RT], 0.4);
        assert!(!log.pressed[pad::RT]);
        log.apply(Change::Released(Button::DPadDown));
        assert!(!log.pressed[pad::DOWN]);
        log.apply(Change::Gone);
        assert_eq!(change_of(&EventType::Connected), None);
        assert_eq!(log, ButtonLog::default());
    }
}
