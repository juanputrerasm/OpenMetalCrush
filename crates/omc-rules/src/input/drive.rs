//! The player's controls as the race session takes them, ported from OpenMTM2 `src/ui/screens/race.js`
//! (`sampleInput`): the keyboard's held keys and presses, and a gamepad either as the game's analog joystick or, with
//! Gamepad steering "Digital (1998)", as the retail game's gamepad mode (MONSTER_EXE_ANALYSIS.md section 7, 0x585da0)
//! pressing the driving keys. Touch, the headset's hands, GOLD's slew mode and spectating are not here (touch and the
//! headset are browser features; slew and spectating come with the game shell).

use super::gamepad::PadSample;
use super::keyboard::HeldKeys;
use openphotex_sim::mtm2::JoystickInput;

/// Gamepad steering (Options, Keys): the analog stick, or the 1998 game's digital mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PadSteering {
    #[default]
    Analog,
    Digital,
}

/// What one frame sends the session: the keys (with the presses folded in), the helicopter, and the joystick when the
/// pad drives.
#[derive(Debug, Clone, Copy, Default)]
pub struct DriveInput {
    pub keys: HeldKeys,
    pub helicopter: bool,
    pub joystick: Option<JoystickInput>,
    pub joystick_handbrake: bool,
}

/// `sampleInput`: `held` the keyboard's sample, `pad` the gamepad's (None with no pad).
pub fn drive_input(mut held: HeldKeys, pad: Option<PadSample>, steering: PadSteering) -> DriveInput {
    if steering == PadSteering::Digital {
        if let Some(p) = pad {
            let n = p.joystick.dead_zone.unwrap_or(0.0);
            let j = p.joystick;
            held.left |= j.x < -n;
            held.right |= j.x > n;
            held.accelerate |= j.y < -n;
            held.brake |= j.y > n;
            held.handbrake |= p.handbrake;
            held.shift_up |= j.shift_up;
            held.shift_down |= j.shift_down;
        }
    }
    // The Extension Action works whatever drives.
    held.extra |= pad.is_some_and(|p| p.extra);
    let driving = held.accelerate || held.brake || held.left || held.right;
    // A gamepad at rest leaves the driving to the keys.
    let stick = if steering == PadSteering::Digital { None } else { pad };
    // Every controller's shift press goes in with the keys' (one-shots the session keeps until a step takes them), so a
    // press is not lost when the stick is dropped for a held drive key.
    if let Some(s) = stick {
        held.shift_up |= s.joystick.shift_up;
        held.shift_down |= s.joystick.shift_down;
    }
    let joystick = stick.filter(|_| !driving).map(|s| JoystickInput { shift_up: false, shift_down: false, ..s.joystick });
    DriveInput {
        keys: held,
        helicopter: held.helicopter,
        joystick_handbrake: joystick.is_some() && stick.is_some_and(|s| s.handbrake),
        joystick,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick(x: f64, y: f64, up: bool) -> PadSample {
        PadSample { joystick: JoystickInput { x, y, dead_zone: Some(0.12), shift_up: up, shift_down: false }, handbrake: false, extra: false }
    }

    #[test]
    fn a_held_drive_key_takes_over_from_the_stick_and_the_pads_shift_still_goes_in() {
        let keys = HeldKeys { accelerate: true, ..Default::default() };
        let d = drive_input(keys, Some(stick(0.5, 0.0, true)), PadSteering::Analog);
        assert!(d.joystick.is_none());
        assert!(d.keys.shift_up);
        let d = drive_input(HeldKeys::default(), Some(stick(0.5, -0.3, true)), PadSteering::Analog);
        let j = d.joystick.unwrap();
        assert_eq!((j.x, j.y, j.shift_up), (0.5, -0.3, false));
        assert!(d.keys.shift_up);
    }

    #[test]
    fn digital_steering_presses_the_keys_past_the_dead_zone() {
        let d = drive_input(HeldKeys::default(), Some(stick(-0.5, -0.5, false)), PadSteering::Digital);
        assert!(d.keys.left && d.keys.accelerate && !d.keys.right && !d.keys.brake);
        assert!(d.joystick.is_none());
        let d = drive_input(HeldKeys::default(), Some(stick(0.1, 0.1, false)), PadSteering::Digital);
        assert!(!d.keys.left && !d.keys.right && !d.keys.accelerate && !d.keys.brake);
    }
}
