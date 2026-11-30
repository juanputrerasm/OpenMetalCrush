//! Gamepad bindings, ported from OpenMTM2 `src/game/input/pad-bindings.js` (the port's own): each action a pad button can
//! press, and the buttons that press it, in the standard mapping's numbering. The left stick steers and the triggers or
//! stick work the pedals; those stay fixed. The options keep only what the player changed (`settings.padBindings`).

use super::bindings::ACTIONS;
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
}

/// A readable name for each standard-mapping button.
pub const PAD_BUTTON_NAMES: [&str; 17] = [
    "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Back", "Start", "Left stick", "Right stick", "D-pad up", "D-pad down",
    "D-pad left", "D-pad right", "Home",
];

/// A button's name; buttons past the standard ones are numbered.
pub fn pad_button_label(i: usize) -> String {
    PAD_BUTTON_NAMES.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("{}", i + 1))
}

/// The actions read by the driving input itself (gamepad.rs), not as keys.
pub const PAD_DRIVE_ACTIONS: [&str; 5] = ["shiftUp", "shiftDown", "handbrake", "zoomIn", "zoomOut"];

/// The actions a button can be given: the keys' actions less the sticks' and triggers', and the zoom (`PAD_ACTIONS`).
pub fn pad_actions() -> Vec<&'static str> {
    const NOT_ON_BUTTONS: [&str; 5] = ["accelerate", "brake", "left", "right", "chat"];
    let mut out: Vec<&'static str> = ACTIONS.iter().map(|a| a.id).filter(|id| !NOT_ON_BUTTONS.contains(id)).collect();
    out.push("zoomOut");
    out.push("zoomIn");
    out
}

/// `DEFAULT_PAD_BINDINGS`.
pub fn default_pad_buttons(id: &str) -> &'static [usize] {
    match id {
        "shiftUp" => &[pad::RB],
        "shiftDown" => &[pad::LB],
        "handbrake" => &[pad::DOWN],
        "helicopter" => &[pad::Y],
        "camera" => &[pad::X],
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

fn is_button(b: usize) -> bool {
    b < 32
}

/// The defaults with the player's changes on top. A saved empty list unbinds the action; unknown actions are ignored.
pub fn merge_pad_bindings(saved: Option<&BTreeMap<String, Vec<usize>>>) -> PadBindings {
    let mut merged = BTreeMap::new();
    for id in pad_actions() {
        let list = saved.and_then(|s| s.get(id)).filter(|l| l.iter().all(|&b| is_button(b)));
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
    let merged = merge_pad_bindings(saved);
    let mut next = saved.cloned().unwrap_or_default();
    for id in pad_actions() {
        if id != action && merged.buttons(id).contains(&button) {
            next.insert(id.to_string(), merged.buttons(id).iter().copied().filter(|&b| b != button).collect());
        }
    }
    next.insert(action.to_string(), vec![button]);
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

/// The race's buttons acting as keys while the race is driven (ui/gamepad-nav.js, the `driving()` loop): each bound
/// button whose state changed between two samples, as its action and whether it went down. The caller presses or lets
/// go of the action's first key.
pub fn pad_key_changes(bindings: &PadBindings, before: &[bool], now: &[bool]) -> Vec<(&'static str, bool)> {
    let at = |v: &[bool], i: usize| v.get(i).copied().unwrap_or(false);
    pad_key_buttons(bindings).into_iter().filter(|&(i, _)| at(now, i) != at(before, i)).map(|(i, action)| (action, at(now, i))).collect()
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
