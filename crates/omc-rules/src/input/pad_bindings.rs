//! Gamepad bindings, ported from OpenMTM2 `src/game/input/pad-bindings.js` (the port's own): each action a pad button can
//! press, and the buttons that press it, in the standard mapping's numbering. The left stick steers and the triggers or
//! stick work the pedals; those stay fixed. The options keep only what the player changed (`settings.padBindings`).

use super::bindings::{ACTIONS, ActionGroup};
use std::collections::BTreeMap;

/// Standard-mapping button numbers (`PAD`).
pub mod pad {
    pub const A: usize = 0;
    pub const B: usize = 1;
    pub const X: usize = 2;
    pub const Y: usize = 3;
    pub const LB: usize = 4;
    pub const RB: usize = 5;
    pub const LT: usize = 6;
    pub const RT: usize = 7;
    pub const BACK: usize = 8;
    pub const START: usize = 9;
    pub const LS: usize = 10;
    pub const RS: usize = 11;
    pub const UP: usize = 12;
    pub const DOWN: usize = 13;
    pub const LEFT: usize = 14;
    pub const RIGHT: usize = 15;
    pub const HOME: usize = 16;
    // Virtual inputs, beyond the existing 0..32 physical button namespace.
    pub const RS_LEFT: usize = 32;
    pub const RS_RIGHT: usize = 33;
    pub const RS_UP: usize = 34;
    pub const RS_DOWN: usize = 35;
    /// A steering wheel's buttons past the standard ones (wheel.rs `extra_button`), up to `EXTRA_END`.
    pub const EXTRA: usize = 36;
    pub const EXTRA_END: usize = 128;
}

/// A readable name for each standard-mapping button.
pub const PAD_BUTTON_NAMES: [&str; 17] = [
    "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Back", "Start", "Left stick click", "Right stick click", "D-pad up", "D-pad down",
    "D-pad left", "D-pad right", "Home",
];

/// A button's name; buttons past the standard ones are numbered.
pub fn pad_button_label(i: usize) -> String {
    match i {
        pad::RS_LEFT => "Right stick left".into(),
        pad::RS_RIGHT => "Right stick right".into(),
        pad::RS_UP => "Right stick up".into(),
        pad::RS_DOWN => "Right stick down".into(),
        pad::EXTRA..pad::EXTRA_END => format!("{}", i - pad::EXTRA + 1),
        _ => PAD_BUTTON_NAMES.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("{}", i + 1)),
    }
}

/// The actions read by the driving input itself (gamepad.rs), not as keys.
pub const PAD_DRIVE_ACTIONS: [&str; 6] = ["nitrous", "shiftUp", "shiftDown", "handbrake", "zoomIn", "zoomOut"];

/// The app reads these directly so that pad camera buttons work independently of keyboard assignments.
pub const PAD_CAMERA_ACTIONS: [&str; 9] = [
    "viewLeft", "viewRight", "cameraUp", "cameraDown", "viewForward", "viewBackward", "recenterCamera", "fovZoomIn", "fovZoomOut",
];

/// The actions a button can be given: the keys' actions less the sticks' and triggers', and the zoom (`PAD_ACTIONS`).
pub fn pad_actions() -> Vec<&'static str> {
    const NOT_ON_BUTTONS: [&str; 5] = ["accelerate", "brake", "left", "right", "chat"];
    ACTIONS.iter().map(|a| a.id).filter(|id| !NOT_ON_BUTTONS.contains(id)).collect()
}

/// `DEFAULT_PAD_BINDINGS`.
pub fn default_pad_buttons(id: &str) -> &'static [usize] {
    match id {
        "shiftUp" => &[pad::RB],
        "shiftDown" => &[pad::LB],
        "handbrake" => &[pad::DOWN],
        "helicopter" => &[pad::Y],
        "camera" => &[pad::X],
        "viewLeft" => &[pad::RS_LEFT],
        "viewRight" => &[pad::RS_RIGHT],
        "cameraUp" => &[pad::RS_UP],
        "cameraDown" => &[pad::RS_DOWN],
        "recenterCamera" => &[pad::RS],
        "dashboard" => &[pad::A],
        "map" => &[pad::B],
        "pause" => &[pad::START],
        "driveMode" => &[pad::UP],
        "zoomOut" => &[pad::LEFT],
        "zoomIn" => &[pad::RIGHT],
        "dragBeams" => &[pad::BACK],
        _ => &[],
    }
}

/// The pad's bindings in force: every pad action's buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadBindings(pub BTreeMap<&'static str, Vec<usize>>);

impl PadBindings {
    pub fn buttons(&self, id: &str) -> &[usize] {
        self.0.get(id).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

pub fn is_right_stick_direction(b: usize) -> bool {
    (pad::RS_LEFT..=pad::RS_DOWN).contains(&b)
}

/// Analog camera directions can be reassigned independently, without changing the fixed driving axes.
pub fn supports_stick_directions(id: &str) -> bool {
    ACTIONS.iter().any(|a| a.id == id && a.group == ActionGroup::Camera)
}

pub fn is_bindable_pad_input(id: &str, b: usize) -> bool {
    b < pad::RS_LEFT || (pad::EXTRA..pad::EXTRA_END).contains(&b) || (is_right_stick_direction(b) && supports_stick_directions(id))
}

/// The defaults with the player's changes on top. A saved empty list unbinds the action; unknown actions are ignored.
pub fn merge_pad_bindings(saved: Option<&BTreeMap<String, Vec<usize>>>) -> PadBindings {
    let mut merged = BTreeMap::new();
    for id in pad_actions() {
        let list = saved.and_then(|s| s.get(id)).filter(|l| l.iter().all(|&b| is_bindable_pad_input(id, b)));
        merged.insert(id, list.cloned().unwrap_or_else(|| default_pad_buttons(id).to_vec()));
    }
    PadBindings(merged)
}

/// The action already on `button`, other than `except`, or None.
pub fn pad_conflict_for(bindings: &PadBindings, button: usize, except: &str) -> Option<&'static str> {
    pad_actions().into_iter().find(|id| *id != except && bindings.buttons(id).contains(&button))
}

/// Gives `button` to `action` alone: the button leaves any other action, and the action keeps only this button.
/// Returns the changes to store.
pub fn bind_pad_button(saved: Option<&BTreeMap<String, Vec<usize>>>, action: &str, button: usize) -> BTreeMap<String, Vec<usize>> {
    let mut next = saved.cloned().unwrap_or_default();
    if !pad_actions().contains(&action) || !is_bindable_pad_input(action, button) { return next; }
    let merged = merge_pad_bindings(saved);
    for id in pad_actions() {
        if id != action && merged.buttons(id).contains(&button) {
            next.insert(id.to_string(), merged.buttons(id).iter().copied().filter(|&b| b != button).collect());
        }
    }
    next.insert(action.to_string(), vec![button]);
    next
}

/// Add or replace one button, preserving all other alternatives.
pub fn edit_pad_binding(saved: Option<&BTreeMap<String, Vec<usize>>>, action: &'static str, slot: Option<usize>, button: usize) -> BTreeMap<String, Vec<usize>> {
    if !pad_actions().contains(&action) || !is_bindable_pad_input(action, button) {
        return saved.cloned().unwrap_or_default();
    }
    let mut merged = merge_pad_bindings(saved);
    let before = merged.clone();
    super::bindings::edit_binding(&mut merged.0, action, slot, button);
    let mut next = saved.cloned().unwrap_or_default();
    for (id, buttons) in merged.0 {
        if before.buttons(id) != buttons.as_slice() {
            next.insert(id.to_string(), buttons);
        }
    }
    next
}

/// Whether any of `buttons` is held, `pressed` being the pad's buttons.
pub fn pad_held(pressed: &[bool], buttons: &[usize]) -> bool {
    buttons.iter().any(|&i| pressed.get(i).copied().unwrap_or(false))
}

/// The button presses that act as keys while driving: button to action, for every bound non-driving action.
pub fn pad_key_buttons(bindings: &PadBindings) -> BTreeMap<usize, &'static str> {
    let mut out = BTreeMap::new();
    for id in pad_actions() {
        if PAD_DRIVE_ACTIONS.contains(&id) {
            continue;
        }
        for &b in bindings.buttons(id) {
            out.entry(b).or_insert(id);
        }
    }
    out
}

/// Edges of an action's combined button state. Holding a second alternative
/// must not trigger another press or release the first while either remains held.
pub fn pad_key_changes(bindings: &PadBindings, before: &[bool], now: &[bool]) -> Vec<(&'static str, bool)> {
    let mut states = BTreeMap::<&'static str, (bool, bool)>::new();
    for (i, action) in pad_key_buttons(bindings) {
        let state = states.entry(action).or_default();
        state.0 |= before.get(i).copied().unwrap_or(false);
        state.1 |= now.get(i).copied().unwrap_or(false);
    }
    states.into_iter().filter_map(|(action, (was, is))| (was != is).then_some((action, is))).collect()
}

/// The first button newly pressed between two samples of a pad's buttons, or None (Options' capture).
pub fn new_press(before: &[bool], now: &[bool]) -> Option<usize> {
    (0..now.len()).find(|&i| now[i] && !before.get(i).copied().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/gamepad.test.mjs
    #[test]
    fn race_buttons_by_default() {
        let keys = pad_key_buttons(&merge_pad_bindings(None));
        assert_eq!(keys.get(&pad::Y), Some(&"helicopter"));
        assert_eq!(keys.get(&pad::X), Some(&"camera"));
        assert_eq!(keys.get(&pad::A), Some(&"dashboard"));
        assert_eq!(keys.get(&pad::B), Some(&"map"));
        assert_eq!(keys.get(&pad::START), Some(&"pause"));
        assert_eq!(keys.get(&pad::RB), None);
    }

    #[test]
    fn camera_direction_buttons_can_be_assigned_independently() {
        let saved = bind_pad_button(None, "viewBackward", pad::LS);
        let saved = bind_pad_button(Some(&saved), "viewForward", pad::BACK);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("viewBackward"), [pad::LS]);
        assert_eq!(b.buttons("viewForward"), [pad::BACK]);
        assert_eq!(b.buttons("recenterCamera"), [pad::RS]);
        assert_eq!(b.buttons("cameraDown"), [pad::RS_DOWN]);
        let before = vec![false; 17];
        let mut held = before.clone();
        held[pad::LS] = true;
        assert!(pad_held(&held, b.buttons("viewBackward")));
        assert_eq!(pad_key_changes(&b, &before, &held), [("viewBackward", true)]);
        assert_eq!(pad_key_changes(&b, &held, &before), [("viewBackward", false)]);
    }

    #[test]
    fn fov_zoom_has_separate_assignable_gamepad_actions() {
        let b = merge_pad_bindings(None);
        assert!(b.buttons("fovZoomIn").is_empty());
        assert!(b.buttons("fovZoomOut").is_empty());
        assert_eq!(b.buttons("zoomIn"), [pad::RIGHT]);
        let saved = bind_pad_button(None, "fovZoomIn", pad::RS_RIGHT);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("fovZoomIn"), [pad::RS_RIGHT]);
        assert!(b.buttons("viewRight").is_empty());
        assert_eq!(b.buttons("zoomIn"), [pad::RIGHT]);
        let mut pressed = vec![false; pad::RS_DOWN + 1];
        pressed[pad::RS_RIGHT] = true;
        assert!(pad_held(&pressed, b.buttons("fovZoomIn")));
        assert!(!pad_held(&pressed, b.buttons("zoomIn")));
    }

    #[test]
    fn zoom_actions_are_unique_and_keep_the_old_pad_bindings() {
        let actions = pad_actions();
        assert_eq!(actions.iter().filter(|&&id| id == "zoomIn").count(), 1);
        assert_eq!(actions.iter().filter(|&&id| id == "zoomOut").count(), 1);
        let b = merge_pad_bindings(None);
        assert_eq!(b.buttons("zoomIn"), [pad::RIGHT]);
        assert_eq!(b.buttons("zoomOut"), [pad::LEFT]);
        let saved = bind_pad_button(None, "zoomIn", pad::A);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("zoomIn"), [pad::A]);
        assert!(b.buttons("dashboard").is_empty());
    }

    #[test]
    fn a_button_given_to_an_action_leaves_the_one_that_had_it() {
        let saved = bind_pad_button(None, "handbrake", pad::B);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("handbrake"), [pad::B]);
        assert!(b.buttons("map").is_empty());
        assert_eq!(pad_conflict_for(&b, pad::B, "map"), Some("handbrake"));
        assert_eq!(pad_key_buttons(&b).get(&pad::B), None);
        assert_eq!(new_press(&[false, false], &[false, true]), Some(1));
        assert_eq!(new_press(&[true], &[true]), None);
    }

    #[test]
    fn right_stick_direction_can_move_to_another_camera_action_or_be_cleared() {
        let saved = bind_pad_button(None, "zoomIn", pad::RS_UP);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("zoomIn"), [pad::RS_UP]);
        assert!(b.buttons("cameraUp").is_empty());
        let mut saved = bind_pad_button(Some(&saved), "cameraDown", pad::RS_RIGHT);
        assert!(merge_pad_bindings(Some(&saved)).buttons("viewRight").is_empty());
        saved.insert("viewLeft".into(), vec![]);
        assert!(merge_pad_bindings(Some(&saved)).buttons("viewLeft").is_empty());
        assert_eq!(bind_pad_button(Some(&saved), "handbrake", pad::RS_DOWN), saved);
    }

    #[test]
    fn alternatives_move_individually_and_share_action_edges() {
        let saved = edit_pad_binding(None, "camera", None, pad::A);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("camera"), [pad::X, pad::A]);
        assert!(b.buttons("dashboard").is_empty());
        let saved = edit_pad_binding(Some(&saved), "camera", None, pad::A);
        assert_eq!(merge_pad_bindings(Some(&saved)).buttons("camera"), [pad::X, pad::A]);
        let saved = edit_pad_binding(Some(&saved), "camera", Some(0), pad::B);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("camera"), [pad::B, pad::A]);
        assert!(b.buttons("map").is_empty());
        let mut a = vec![false; 17];
        let none = a.clone();
        a[pad::A] = true;
        let mut both = a.clone();
        both[pad::B] = true;
        let mut second = none.clone();
        second[pad::B] = true;
        assert_eq!(pad_key_changes(&b, &none, &a), [("camera", true)]);
        assert!(pad_key_changes(&b, &a, &both).is_empty());
        assert!(pad_key_changes(&b, &both, &second).is_empty());
        assert_eq!(pad_key_changes(&b, &second, &none), [("camera", false)]);
        let saved = edit_pad_binding(Some(&saved), "horn", None, pad::A);
        let b = merge_pad_bindings(Some(&saved));
        assert_eq!(b.buttons("camera"), [pad::B]);
        assert_eq!(b.buttons("horn"), [pad::A]);
    }

    // ui/gamepad-nav.js: while driving, the bound buttons press and let go of their actions' keys; the drive's own
    // buttons (bumpers, D-pad down, left and right) are not keys.
    #[test]
    fn race_buttons_press_and_release_their_actions() {
        let b = merge_pad_bindings(None);
        let mut before = vec![false; 17];
        let mut now = before.clone();
        now[pad::START] = true;
        now[pad::X] = true;
        now[pad::RB] = true;
        now[pad::LEFT] = true;
        let mut down = pad_key_changes(&b, &before, &now);
        down.sort();
        assert_eq!(down, vec![("camera", true), ("pause", true)]);
        before = now.clone();
        assert!(pad_key_changes(&b, &before, &now).is_empty());
        now[pad::X] = false;
        now[pad::UP] = true;
        let mut next = pad_key_changes(&b, &before, &now);
        next.sort();
        assert_eq!(next, vec![("camera", false), ("driveMode", true)]);
    }
}
