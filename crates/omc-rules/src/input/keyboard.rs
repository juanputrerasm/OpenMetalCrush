//! Keyboard driving input, ported from OpenMTM2 `src/game/input/keyboard.js` (the actions of MONSTER_EXE_ANALYSIS.md
//! section 7): arrows or WASD to drive, Q / Z (or Page Up / Down) to shift, B for an Evolution truck's handbrake, H for
//! the helicopter, from the bindings (bindings.rs). The app feeds it the window's key events.

use super::bindings::{merge_bindings, Bindings};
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

    /// A key went down. A repeat is ignored, and a combination (Ctrl, Alt or Cmd with a key) is never a single key's
    /// action. Returns whether the key drives the truck (the browser's `preventDefault`).
    pub fn key_down(&mut self, code: &str, repeat: bool, combination: bool) -> bool {
        if repeat || combination {
            return false;
        }
        self.down.insert(code.to_string());
        let b = &self.bindings;
        if b.is("shiftUp", code) {
            self.shift_up = true;
        }
        if b.is("shiftDown", code) {
            self.shift_down = true;
        }
        if b.is("helicopter", code) {
            self.helicopter = true;
        }
        if b.is("autoStage", code) {
            self.auto_stage = true;
        }
        if b.is("driveMode", code) {
            self.drive_mode = true;
        }
        ["accelerate", "brake", "left", "right", "handbrake"].iter().any(|a| b.is(a, code))
    }

    pub fn key_up(&mut self, code: &str) {
        self.down.remove(code);
    }

    /// The window lost the focus: nothing is held.
    pub fn blur(&mut self) {
        self.down.clear();
    }

    /// Whether `code` is down.
    pub fn is_down(&self, code: &str) -> bool {
        self.down.contains(code)
    }

    /// Whether any of `action`'s keys is down.
    pub fn held(&self, action: &str) -> bool {
        self.bindings.keys(action).iter().any(|c| self.down.contains(c))
    }

    /// The held keys, plus the shift, helicopter, Auto Stage and Drive Mode presses since the last call.
    pub fn sample(&mut self) -> HeldKeys {
        let held = HeldKeys {
            accelerate: self.held("accelerate"),
            brake: self.held("brake"),
            left: self.held("left"),
            right: self.held("right"),
            handbrake: self.held("handbrake"),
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
}
