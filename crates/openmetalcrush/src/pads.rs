//! Gamepads through gilrs, as OpenMTM2's `src/game/input/gamepad.js` reads the browser's Gamepad API: each pad's axes
//! centred to -1..1 (down and right positive, as a browser reports them) and its buttons in the standard mapping's
//! numbering, then the port's rules (omc-rules `input::gamepad`). Rumble through gilrs's force feedback.

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, MappingSource};
use omc_rules::input::gamepad::{choose_pad, PadState, RumbleSend};
use std::collections::HashMap;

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

pub struct Pads {
    gilrs: Option<Gilrs>,
    logs: HashMap<GamepadId, ButtonLog>,
    effect: Option<Effect>,
    pub chosen: Option<(GamepadId, PadState)>,
}

impl Pads {
    pub fn new() -> Pads {
        Pads { gilrs: Gilrs::new().ok(), logs: HashMap::new(), effect: None, chosen: None }
    }

    /// Reads the pads' events and picks the one to use (`choosePad`).
    pub fn update(&mut self) {
        let Some(g) = self.gilrs.as_mut() else { return };
        while let Some(ev) = g.next_event() {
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
                };
                (id, state)
            })
            .collect();
        let states: Vec<PadState> = pads.iter().map(|(_, s)| s.clone()).collect();
        self.chosen = choose_pad(&states).map(|i| pads[i].clone());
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
    use omc_rules::input::pad_bindings::pad;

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
