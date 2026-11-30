//! The fly-by camera's keys (fly_camera.rs), by control scheme, ported from OpenMTM2 `src/game/input/fly-controls.js`:
//! `fly_input` turns the set of keys held (KeyboardEvent.code) into the camera's input.
//!
//! Traxx is JSTrackViewer's layout. Tv is the flight engine's own default layout, which Monster Truck Madness still
//! carries in its INI code (MTM1_MONSTER_EXE_ANALYSIS.md 3: leftKey, rightKey, upKey, downKey, throttleUpKey,
//! throttleDownKey, rollLeftKey, rollRightKey, with the scan codes of the arrows, A, Z, Home and Page Up). As in a
//! flight game, Up puts the nose down. Hb is Hellbender's layout as the user gave it (OpenMTM2 docs/CHANGELOG.md 1.3):
//! the arrows, X and Z for the speed, F for the turbo thrust, and no roll keys.

use crate::fly_camera::FlyInput;
use crate::settings::FlyControls;
use crate::strings::Strings;
use std::collections::{BTreeSet, HashSet};

/// One of the camera's input axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlyAxis {
    Travel,
    Yaw,
    Climb,
    Pitch,
    Roll,
    Throttle,
    Turbo,
}

/// An axis and its keys with their signs, the positive one first.
pub type AxisKeys = (FlyAxis, &'static [(&'static str, f64)]);

const PITCH: AxisKeys = (FlyAxis::Pitch, &[("ArrowDown", 1.0), ("ArrowUp", -1.0)]);
const YAW: AxisKeys = (FlyAxis::Yaw, &[("ArrowRight", 1.0), ("ArrowLeft", -1.0)]);

const TRAXX_KEYS: &[AxisKeys] = &[
    (FlyAxis::Travel, &[("ArrowUp", 1.0), ("ArrowDown", -1.0)]),
    YAW,
    (FlyAxis::Climb, &[("KeyA", 1.0), ("KeyZ", -1.0)]),
    (FlyAxis::Pitch, &[("PageUp", 1.0), ("PageDown", -1.0)]),
];
const TV_KEYS: &[AxisKeys] = &[
    PITCH,
    YAW,
    (FlyAxis::Roll, &[("PageUp", 1.0), ("Home", -1.0)]),
    (FlyAxis::Throttle, &[("KeyA", 1.0), ("KeyZ", -1.0)]),
];
const HB_KEYS: &[AxisKeys] = &[PITCH, YAW, (FlyAxis::Throttle, &[("KeyX", 1.0), ("KeyZ", -1.0)]), (FlyAxis::Turbo, &[("KeyF", 1.0)])];

/// `FLY_KEYS`: a scheme's axes and their keys, in order.
pub fn fly_keys(scheme: FlyControls) -> &'static [AxisKeys] {
    match scheme {
        FlyControls::Traxx => TRAXX_KEYS,
        FlyControls::Tv => TV_KEYS,
        FlyControls::Hb => HB_KEYS,
    }
}

/// `FLY_HELP`: one line saying how a scheme is flown, for the caption and the console (a message tag).
pub fn fly_help(scheme: FlyControls) -> &'static str {
    match scheme {
        FlyControls::Traxx => "Arrows move and turn, A and Z climb and sink, Page Up and Page Down tilt, drag the mouse to look, wheel to zoom",
        FlyControls::Tv => "Arrows steer (Up is nose down), A and Z throttle, Home and Page Up roll",
        FlyControls::Hb => "Arrows steer (Up is nose down), X and Z speed up and slow down, F is the turbo thrust",
    }
}

/// Whether the mouse looks around and the wheel zooms in this scheme.
pub fn fly_uses_mouse(scheme: FlyControls) -> bool {
    scheme == FlyControls::Traxx
}

/// The camera's input from the keys held (the mouse's fields left 0).
pub fn fly_input(scheme: FlyControls, held: &HashSet<String>) -> FlyInput {
    let mut out = FlyInput::default();
    for &(axis, keys) in fly_keys(scheme) {
        let v: f64 = keys.iter().filter(|(code, _)| held.contains(*code)).map(|&(_, sign)| sign).sum();
        let slot = match axis {
            FlyAxis::Travel => &mut out.travel,
            FlyAxis::Yaw => &mut out.yaw,
            FlyAxis::Climb => &mut out.climb,
            FlyAxis::Pitch => &mut out.pitch,
            FlyAxis::Roll => &mut out.roll,
            FlyAxis::Throttle => &mut out.throttle,
            FlyAxis::Turbo => &mut out.turbo,
        };
        *slot = v;
    }
    out
}

/// Every key a scheme uses (the browser keeps the page from scrolling with them).
pub fn fly_key_codes(scheme: FlyControls) -> BTreeSet<&'static str> {
    fly_keys(scheme).iter().flat_map(|(_, keys)| keys.iter().map(|&(code, _)| code)).collect()
}

fn key_name(code: &str) -> &str {
    match code {
        "ArrowUp" => "Up",
        "ArrowDown" => "Down",
        "ArrowLeft" => "Left",
        "ArrowRight" => "Right",
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        _ => code.strip_prefix("Key").unwrap_or(code),
    }
}

/// What each axis's two keys do, the positive one first, by scheme.
fn axis_words(scheme: FlyControls, axis: FlyAxis) -> &'static [&'static str] {
    if scheme == FlyControls::Traxx {
        match axis {
            FlyAxis::Travel => &["forward", "back"],
            FlyAxis::Yaw => &["turn right", "turn left"],
            FlyAxis::Climb => &["climb", "sink"],
            FlyAxis::Pitch => &["tilt up", "tilt down"],
            _ => &[],
        }
    } else {
        match axis {
            FlyAxis::Pitch => &["nose up", "nose down"],
            FlyAxis::Yaw => &["turn right", "turn left"],
            FlyAxis::Roll => &["roll right", "roll left"],
            FlyAxis::Throttle => &["faster", "slower"],
            FlyAxis::Turbo => &["turbo thrust"],
            _ => &[],
        }
    }
}

/// The keys of a scheme as lines for the screen (the fly-by's O key), "Up: forward", and after them the keys every
/// scheme has. `following` adds what the keys do while the camera follows the course; `course` whether the track has
/// one to follow.
pub fn fly_key_lines(scheme: FlyControls, following: bool, course: bool, t: &Strings) -> Vec<String> {
    let mut lines = Vec::new();
    for &(axis, keys) in fly_keys(scheme) {
        let words = axis_words(scheme, axis);
        for &(code, sign) in keys {
            if let Some(word) = words.get(if sign > 0.0 { 0 } else { 1 }) {
                lines.push(format!("{}: {}", t.tr(key_name(code)), t.tr(word)));
            }
        }
    }
    if fly_uses_mouse(scheme) {
        lines.push(t.tr("Mouse drag: look"));
        lines.push(t.tr("Mouse wheel: zoom"));
    }
    if following {
        lines.push(t.tr("Up, Down: follow faster, slower"));
    }
    lines.push(t.tr("C: change the controls"));
    if course {
        lines.push(t.tr(if following { "T: stop following the course" } else { "T: follow the course" }));
    }
    lines.push(t.tr("O: show or hide this list"));
    lines.push(t.tr("Esc: pause"));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use FlyControls::{Hb, Traxx, Tv};

    fn keys(codes: &[&str]) -> HashSet<String> {
        codes.iter().map(|c| c.to_string()).collect()
    }

    #[test]
    fn the_mouse_is_traxxs_and_the_keys_kept_from_the_page() {
        assert!(fly_uses_mouse(Traxx));
        assert!(!fly_uses_mouse(Tv));
        assert!(fly_key_codes(Tv).contains("Home") && fly_key_codes(Traxx).contains("PageDown"));
    }

    #[test]
    fn hellbender_x_and_z_for_the_speed_f_for_the_turbo_and_no_roll_keys() {
        let i = fly_input(Hb, &keys(&["KeyX", "KeyF", "ArrowUp", "ArrowLeft"]));
        assert_eq!((i.pitch, i.yaw, i.throttle, i.turbo, i.roll), (-1.0, -1.0, 1.0, 1.0, 0.0));
        assert_eq!(fly_input(Hb, &keys(&["KeyZ"])).throttle, -1.0);
        assert!(!fly_key_codes(Hb).contains("Home") && !fly_key_codes(Hb).contains("KeyA"));
        // Terminal Velocity keeps A and Z, and has no turbo.
        assert_eq!(fly_input(Tv, &keys(&["KeyA", "KeyF"])).throttle, 1.0);
        assert_eq!(fly_input(Tv, &keys(&["KeyF"])).turbo, 0.0);
    }

    #[test]
    fn the_list_of_keys_the_o_key_shows_each_schemes_own_then_the_common_ones() {
        let t = Strings::default();
        let has = |lines: &[String], s: &str| lines.iter().any(|l| l == s);
        let traxx = fly_key_lines(Traxx, false, true, &t);
        assert!(has(&traxx, "Up: forward") && has(&traxx, "A: climb") && has(&traxx, "Mouse drag: look"));
        assert!(has(&traxx, "T: follow the course") && has(&traxx, "O: show or hide this list"));
        let hb = fly_key_lines(Hb, true, true, &t);
        assert!(has(&hb, "X: faster") && has(&hb, "F: turbo thrust") && has(&hb, "Up: nose down"));
        assert!(has(&hb, "T: stop following the course") && has(&hb, "Up, Down: follow faster, slower"));
        assert!(!hb.iter().any(|l| l.starts_with("Mouse")));
        assert!(!fly_key_lines(Tv, false, false, &t).iter().any(|l| l.contains("the course")));
    }
}
