//! Keyboard driving input, ported from OpenMTM2 `src/game/input/keyboard.js` (the actions of MONSTER_EXE_ANALYSIS.md
//! section 7): arrows or WASD to drive, Q / Z (or Page Up / Down) to shift, B for an Evolution truck's handbrake, H for
//! the helicopter, from the bindings (bindings.rs). The app feeds it the window's key events.

use super::bindings::{is_fov_action, merge_bindings, Bindings};
use std::collections::BTreeMap;
use std::collections::HashSet;

/// The keys the player holds, plus the one-shot presses since the last sample (`sample()`'s result).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldKeys {
    pub accelerate: bool,
    pub brake: bool,
    pub left: bool,
    pub right: bool,
    pub handbrake: bool,
    pub nitrous: bool,
    pub shift_up: bool,
    pub shift_down: bool,
    pub helicopter: bool,
    pub auto_stage: bool,
    pub drive_mode: bool,
}

/// `createKeyboardInput`: the keys down and the presses not yet sampled.
#[derive(Debug, Clone)]
pub struct KeyboardInput {
    bindings: Bindings,
    down: HashSet<String>,
    shift_modifier: bool,
    shift_up: bool,
    shift_down: bool,
    helicopter: bool,
    auto_stage: bool,
    drive_mode: bool,
}

impl KeyboardInput {
    pub fn new(saved: Option<&BTreeMap<String, Vec<String>>>) -> KeyboardInput {
        KeyboardInput {
            bindings: merge_bindings(saved),
            down: HashSet::new(),
            shift_modifier: false,
            shift_up: false,
            shift_down: false,
            helicopter: false,
            auto_stage: false,
            drive_mode: false,
        }
    }

    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// A key went down. A repeat re-holds a held key the window lost track of (a focus change or a panel taking
    /// events) without firing its press again. A combination reserved by the caller is ignored. Unclaimed Ctrl inputs
    /// in a normal race are passed as ordinary keys. Returns whether the key drives the truck (the browser's
    /// `preventDefault`).
    pub fn key_down(&mut self, code: &str, repeat: bool, combination: bool) -> bool {
        if combination {
            return false;
        }
        if repeat {
            self.down.insert(code.to_string());
            return false;
        }
        self.down.insert(code.to_string());
        let b = &self.bindings;
        if self.shift_held() && b.shift_fov_uses(code) {
            return false;
        }
        let pulses = ["shiftUp", "shiftDown", "helicopter", "autoStage", "driveMode"].map(|a| (a, b.is(a, code)));
        let drives = ["accelerate", "brake", "left", "right", "handbrake", "nitrous"].iter().any(|a| b.is(a, code));
        for (action, pressed) in pulses { if pressed { self.press_action(action); } }
        drives
    }

    /// Mark a key as still held across a screen change, without firing its press.
    pub fn hold(&mut self, code: &str) {
        self.down.insert(code.to_string());
    }

    /// Button-triggered actions do not require a keyboard binding.
    pub fn press_action(&mut self, action: &str) {
        match action {
            "shiftUp" => self.shift_up = true,
            "shiftDown" => self.shift_down = true,
            "helicopter" => self.helicopter = true,
            "autoStage" => self.auto_stage = true,
            "driveMode" => self.drive_mode = true,
            _ => {}
        }
    }

    pub fn key_up(&mut self, code: &str) {
        self.down.remove(code);
    }

    /// The window lost the focus: nothing is held.
    pub fn blur(&mut self) {
        self.down.clear();
        self.shift_modifier = false;
    }

    /// The platform's modifier state also covers a key already held when focus arrived.
    pub fn set_shift_modifier(&mut self, held: bool) {
        self.shift_modifier = held;
    }

    /// Whether `code` is down.
    pub fn is_down(&self, code: &str) -> bool {
        self.down.contains(code)
    }

    fn shift_held(&self) -> bool {
        self.shift_modifier || self.down.contains("ShiftLeft") || self.down.contains("ShiftRight")
    }

    /// Whether an action's key or explicit Shift+key FOV chord is held.
    pub fn held(&self, action: &str) -> bool {
        let shift = self.shift_held();
        self.bindings.keys(action).iter().any(|c| {
            if let Some(base) = c.strip_prefix("Shift+") {
                is_fov_action(action) && shift && self.down.contains(base)
            } else {
                self.down.contains(c) && !(shift && self.bindings.shift_fov_uses(c))
            }
        })
    }

    /// The held keys, plus the shift, helicopter, Auto Stage and Drive Mode presses since the last call.
    pub fn sample(&mut self) -> HeldKeys {
        let held = HeldKeys {
            accelerate: self.held("accelerate"),
            brake: self.held("brake"),
            left: self.held("left"),
            right: self.held("right"),
            handbrake: self.held("handbrake"),
            nitrous: self.held("nitrous"),
            shift_up: self.shift_up,
            shift_down: self.shift_down,
            helicopter: self.helicopter,
            auto_stage: self.auto_stage,
            drive_mode: self.drive_mode,
        };
        self.shift_up = false;
        self.shift_down = false;
        self.helicopter = false;
        self.auto_stage = false;
        self.drive_mode = false;
        held
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/bindings.test.mjs "the keyboard follows rebinding"
    #[test]
    fn nitrous_is_held_and_respects_existing_bindings() {
        let mut keys = KeyboardInput::new(None);
        keys.key_down("KeyE", false, false);
        assert!(keys.sample().nitrous && keys.sample().nitrous);
        keys.key_up("KeyE");
        assert!(!keys.sample().nitrous);
        let saved = BTreeMap::from([("horn".to_string(), vec!["KeyE".to_string()])]);
        let mut keys = KeyboardInput::new(Some(&saved));
        keys.key_down("KeyE", false, false);
        assert!(!keys.sample().nitrous);
    }

    #[test]
    fn the_keyboard_follows_rebinding() {
        let mut saved = BTreeMap::new();
        saved.insert("accelerate".to_string(), vec!["KeyI".to_string()]);
        saved.insert("helicopter".to_string(), vec!["KeyJ".to_string()]);
        let mut input = KeyboardInput::new(Some(&saved));
        input.key_down("KeyI", false, false);
        input.key_down("KeyW", false, false);
        input.key_down("KeyJ", false, false);
        let held = input.sample();
        assert!(held.accelerate);
        assert!(held.helicopter);
        input.key_up("KeyI");
        assert!(!input.sample().accelerate);
    }

    #[test]
    fn fov_shift_chord_only_overrides_its_own_plain_key() {
        let mut input = KeyboardInput::new(None);
        input.key_down("Minus", false, false);
        assert!(input.held("cameraUp"));
        assert!(!input.held("fovZoomOut"));
        input.key_down("ShiftLeft", false, false);
        input.key_down("KeyW", false, false);
        assert!(input.held("fovZoomOut"));
        assert!(!input.held("cameraUp"));
        assert!(input.held("accelerate"));
        assert!(!input.held("zoomOut"));
        input.key_up("ShiftLeft");
        assert!(!input.held("fovZoomOut"));
        assert!(input.held("cameraUp"));
        input.key_up("Minus");
        input.key_down("ShiftRight", false, false);
        input.key_down("NumpadAdd", false, false);
        assert!(input.held("fovZoomIn"));
        assert!(!input.held("cameraDown"));
        input.blur();
        assert!(!input.held("fovZoomIn"));
        let saved = BTreeMap::from([("fovZoomIn".into(), vec!["KeyJ".into()])]);
        let mut input = KeyboardInput::new(Some(&saved));
        input.key_down("KeyJ", false, false);
        assert!(input.held("fovZoomIn"));
        input.key_down("ShiftLeft", false, false);
        input.key_down("Equal", false, false);
        assert!(input.held("cameraDown"), "remapping removes the former Shift chord");
    }

    #[test]
    fn presses_are_one_shots_and_combinations_are_not_keys() {
        let mut input = KeyboardInput::new(None);
        input.key_down("KeyQ", false, false);
        assert!(input.sample().shift_up);
        assert!(!input.sample().shift_up);
        input.key_down("KeyW", false, true);
        assert!(!input.sample().accelerate);
        input.key_down("KeyW", false, false);
        input.blur();
        assert!(!input.sample().accelerate);
    }

    #[test]
    fn a_repeat_restores_a_held_key_after_blur_without_firing_a_press() {
        let mut input = KeyboardInput::new(None);
        input.key_down("ArrowUp", false, false);
        input.key_down("KeyQ", false, false);
        input.sample();
        input.blur();
        assert!(!input.sample().accelerate);
        input.key_down("ArrowUp", true, false);
        input.key_down("KeyQ", true, false);
        let held = input.sample();
        assert!(held.accelerate);
        assert!(!held.shift_up, "a repeat must not fire a one-shot press");
        assert!(!input.key_down("ArrowUp", true, true), "a reserved combination is still ignored");
    }

    #[test]
    fn held_keys_carried_across_a_screen_change_do_not_fire_presses() {
        let mut input = KeyboardInput::new(None);
        input.hold("ArrowUp");
        input.hold("KeyQ");
        let held = input.sample();
        assert!(held.accelerate);
        assert!(!held.shift_up);
        input.key_up("ArrowUp");
        assert!(!input.sample().accelerate);
    }
}
