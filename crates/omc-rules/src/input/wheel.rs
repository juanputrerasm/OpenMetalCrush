//! A steering wheel and its pedals as the game's analog joystick, with OpenMTM2 `src/game/input/wheel.js`.
//!
//! Every make numbers its axes its own way, and the pedals may be a USB device of their own, so nothing is guessed:
//! Options (Keys, Gamepad, Steering wheel) asks for each control in turn and keeps which device's axis it is, where it
//! rests and where it ends (`WheelCapture`). The wheel's buttons are bound as a gamepad's are (pad_bindings.rs).

use super::pad_bindings::pad;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One of the wheel's controls: a device's axis, its value let go and its value turned right or fully down.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WheelControl {
    pub device: String,
    pub axis: u32,
    pub rest: f64,
    pub full: f64,
}

/// `settings.wheel`. `turn` is the percent of the wheel's own turn each way that reaches full lock, `dead_zone` percent
/// of its turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WheelSettings {
    pub on: bool,
    pub turn: u32,
    pub dead_zone: u32,
    pub steer: Option<WheelControl>,
    pub throttle: Option<WheelControl>,
    pub brake: Option<WheelControl>,
}

impl Default for WheelSettings {
    fn default() -> Self {
        WheelSettings { on: false, turn: 100, dead_zone: 0, steer: None, throttle: None, brake: None }
    }
}

/// The controls Options sets (`WHEEL_CONTROLS`), in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelPart {
    Steer,
    Throttle,
    Brake,
}

impl WheelPart {
    pub const ALL: [WheelPart; 3] = [WheelPart::Steer, WheelPart::Throttle, WheelPart::Brake];

    pub fn label(self) -> &'static str {
        match self {
            WheelPart::Steer => "Steering",
            WheelPart::Throttle => "Accelerate",
            WheelPart::Brake => "Brake",
        }
    }

    /// What the player is asked to do.
    pub fn ask(self) -> &'static str {
        match self {
            WheelPart::Steer => "Turn the wheel to the right, about half way...",
            WheelPart::Throttle => "Press the accelerator pedal all the way, then let it go...",
            WheelPart::Brake => "Press the brake pedal all the way, then let it go...",
        }
    }
}

impl WheelSettings {
    pub fn control(&self, part: WheelPart) -> Option<&WheelControl> {
        match part {
            WheelPart::Steer => self.steer.as_ref(),
            WheelPart::Throttle => self.throttle.as_ref(),
            WheelPart::Brake => self.brake.as_ref(),
        }
    }

    pub fn set(&mut self, part: WheelPart, control: Option<WheelControl>) {
        match part {
            WheelPart::Steer => self.steer = control,
            WheelPart::Throttle => self.throttle = control,
            WheelPart::Brake => self.brake = control,
        }
    }
}

/// An axis (or an analog button) of a connected device as it was last reported.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelReading {
    pub device: String,
    pub axis: u32,
    /// Reported as a button (a pedal some mappings make a trigger): never the steering.
    pub button: bool,
    pub value: f64,
}

/// What the wheel gives: `steer` -1 (left) to 1, the pedals 0 to 1, the dead zone as a share of the wheel's turn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct WheelSample {
    pub steer: f64,
    pub throttle: f64,
    pub brake: f64,
    pub dead_zone: f64,
}

/// The share of a pedal's travel at each end that counts as let go and as fully down: worn pedals reach neither end.
const PEDAL_REST: f64 = 0.03;
const PEDAL_FULL: f64 = 0.95;

fn share(c: &WheelControl, value: f64) -> f64 {
    let s = (value - c.rest) / (c.full - c.rest);
    if s.is_finite() { s } else { 0.0 }
}

/// What the wheel gives now, or None when it is off, has no steering set or is not connected (`wheelSample`). An axis
/// that has not moved yet is not among the readings: it is at rest.
pub fn wheel_sample(wheel: &WheelSettings, connected: &[&str], readings: &[WheelReading]) -> Option<WheelSample> {
    let steer = wheel.steer.as_ref().filter(|c| wheel.on && connected.contains(&c.device.as_str()))?;
    let read = |c: &WheelControl| readings.iter().find(|r| r.axis == c.axis && r.device == c.device).map_or(0.0, |r| share(c, r.value));
    let pedal = |c: &Option<WheelControl>| c.as_ref().map_or(0.0, |c| ((read(c) - PEDAL_REST) / (PEDAL_FULL - PEDAL_REST)).clamp(0.0, 1.0));
    Some(WheelSample {
        steer: (read(steer) / (wheel.turn.clamp(10, 100) as f64 / 100.0)).clamp(-1.0, 1.0),
        throttle: pedal(&wheel.throttle),
        brake: pedal(&wheel.brake),
        dead_zone: wheel.dead_zone.min(25) as f64 / 100.0,
    })
}

/// The number a wheel's button past the standard ones is bound by, from the low half of its code: a HID button's number
/// (macOS), its index (Windows) or an evdev code (Linux: the joystick's 0x120 on, then `BTN_TRIGGER_HAPPY`'s 0x2c0 on).
pub fn extra_button(code: u32) -> Option<usize> {
    let n = match code & 0xffff {
        c @ 0x120..=0x12f => c - 0x120,
        c @ 0x2c0..=0x2e7 => c - 0x2c0 + 16,
        c @ 0..=63 => c,
        _ => return None,
    };
    Some(pad::EXTRA + n as usize)
}

/// How an axis is named in Options: its number (a HID axis counts from its first, X).
pub fn axis_number(axis: u32) -> u32 {
    let low = axis & 0xffff;
    if (0x30..=0x39).contains(&low) { low - 0x30 + 1 } else { low + 1 }
}

#[derive(Debug, Clone, Copy)]
struct Seen {
    first: f64,
    min: f64,
    max: f64,
}

/// Options' wait for one control: `feed` each frame's readings until it gives the control.
#[derive(Debug, Clone)]
pub struct WheelCapture {
    pub part: WheelPart,
    seen: HashMap<(String, u32), Seen>,
}

impl WheelCapture {
    pub fn new(part: WheelPart) -> WheelCapture {
        WheelCapture { part, seen: HashMap::new() }
    }

    pub fn feed(&mut self, readings: &[WheelReading]) -> Option<WheelControl> {
        for r in readings {
            let v = r.value;
            // An axis is first heard of when it moves: where it is then is where it was.
            let s = self.seen.entry((r.device.clone(), r.axis)).or_insert(Seen { first: v, min: v, max: v });
            s.min = s.min.min(v);
            s.max = s.max.max(v);
            let found = |rest: f64, full: f64| Some(WheelControl { device: r.device.clone(), axis: r.axis, rest, full });
            if self.part == WheelPart::Steer {
                // A wheel is centred on 0; a pedal at rest at either end has not moved.
                if !r.button && v.abs() > 0.4 && (v - s.first).abs() > 0.2 {
                    return found(0.0, v.signum());
                }
                continue;
            }
            // A pedal: down more than half its axis, and back where it started.
            let travel = s.max - s.min;
            if travel > 0.5 && (v - s.first).abs() <= 0.15 * travel {
                return found(v, if s.max - s.first > s.first - s.min { s.max } else { s.min });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    // tests/wheel.test.mjs
    use super::*;

    fn reading(device: &str, axis: u32, value: f64) -> WheelReading {
        WheelReading { device: device.into(), axis, button: false, value }
    }

    fn control(device: &str, axis: u32, rest: f64, full: f64) -> Option<WheelControl> {
        Some(WheelControl { device: device.into(), axis, rest, full })
    }

    fn feed(part: WheelPart, device: &str, axis: u32, values: &[f64]) -> Option<WheelControl> {
        let mut c = WheelCapture::new(part);
        values.iter().find_map(|&v| c.feed(&[reading("Wheel", 9, 0.05), reading(device, axis, v)]))
    }

    #[test]
    fn steering_is_the_axis_turned_and_never_a_pedal_at_its_rest() {
        assert_eq!(feed(WheelPart::Steer, "Wheel", 0, &[0.0, -0.1, -0.2, -0.3, -0.45]), control("Wheel", 0, 0.0, -1.0));
        assert_eq!(feed(WheelPart::Steer, "Wheel", 1, &[-1.0, -0.95]), None);
    }

    #[test]
    fn a_pedal_is_the_axis_pressed_and_let_go_with_the_end_it_rests_at() {
        assert_eq!(feed(WheelPart::Throttle, "Pedals", 1, &[1.0, 0.4, -0.9, 0.2, 1.0]), control("Pedals", 1, 1.0, -0.9));
        assert_eq!(feed(WheelPart::Throttle, "Pedals", 1, &[-0.98, 0.0, 1.0, 0.0, -1.0]), control("Pedals", 1, -1.0, 1.0));
        assert_eq!(feed(WheelPart::Brake, "Pedals", 1, &[-0.1, -0.6, -1.0, -0.5, 0.0]), control("Pedals", 1, 0.0, -1.0), "one axis for both pedals");
        assert_eq!(feed(WheelPart::Brake, "Pedals", 1, &[1.0, 0.4, -0.9]), None, "still down");
    }

    #[test]
    fn the_wheel_steers_and_its_pedals_drive_from_their_own_device() {
        let mut w = WheelSettings { on: true, turn: 50, dead_zone: 3, steer: control("Wheel", 0, 0.0, 1.0), throttle: control("Pedals", 1, -1.0, 1.0), brake: control("Pedals", 2, 1.0, -1.0) };
        let sample = |w: &WheelSettings, steer: f64, throttle: f64, brake: f64| {
            wheel_sample(w, &["Pedals", "Wheel"], &[reading("Wheel", 0, steer), reading("Pedals", 1, throttle), reading("Pedals", 2, brake)])
        };
        assert_eq!(sample(&w, 0.25, 1.0, 1.0), Some(WheelSample { steer: 0.5, throttle: 1.0, brake: 0.0, dead_zone: 0.03 }));
        assert_eq!(sample(&w, -0.8, -1.0, -1.0), Some(WheelSample { steer: -1.0, throttle: 0.0, brake: 1.0, dead_zone: 0.03 }));
        // Nothing has moved yet: straight ahead, both pedals up.
        assert_eq!(wheel_sample(&w, &["Wheel"], &[]), Some(WheelSample { dead_zone: 0.03, ..Default::default() }));
        assert_eq!(wheel_sample(&w, &["Pedals"], &[]), None, "unplugged");
        w.on = false;
        assert_eq!(sample(&w, 0.25, 1.0, 1.0), None);
    }

    #[test]
    fn buttons_past_the_standard_ones_have_numbers_of_their_own() {
        assert_eq!(extra_button(9 << 16 | 21), Some(pad::EXTRA + 21));
        assert_eq!(extra_button(1 << 16 | 0x124), Some(pad::EXTRA + 4));
        assert_eq!(extra_button(1 << 16 | 0x2c3), Some(pad::EXTRA + 19));
        assert_eq!(extra_button(0x300), None);
        assert_eq!((axis_number(1 << 16 | 0x32), axis_number(2)), (3, 3));
    }
}
