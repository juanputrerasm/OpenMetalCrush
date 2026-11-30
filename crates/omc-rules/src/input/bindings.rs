//! Keyboard bindings, ported from OpenMTM2 `src/game/input/bindings.js`: each action maps to the key codes that trigger
//! it. Codes are the W3C `KeyboardEvent.code` names ("KeyW", "ArrowUp"), which winit's `KeyCode` also follows. The
//! options keep only what the player changed (`settings.bindings`).

use std::collections::BTreeMap;

/// An action and the game's own tag for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
}

const fn a(id: &'static str, label: &'static str) -> Action {
    Action { id, label }
}

/// The actions, in the order the options list them (`ACTIONS`).
pub const ACTIONS: &[Action] = &[
    a("accelerate", "Accelerate"),
    a("brake", "Brake"),
    a("left", "Turn Left"),
    a("right", "Turn Right"),
    a("shiftUp", "Shift Up"),
    a("shiftDown", "Shift Down"),
    // 4x4 Evolution's own "Emergency Brake": held, the rear brakes lock.
    a("handbrake", "Emergency Brake"),
    // 4x4 Evolution's own: the transfer case.
    a("driveMode", "Drive Mode"),
    a("helicopter", "Helicopter"),
    a("autoStage", "Auto Stage"),
    a("horn", "Horn"),
    a("yeehaw", "YeeHaw"),
    a("camera", "Camera"),
    // The game's Camera key (MONSTER_EXE_ANALYSIS.md 11): the camera to the truck before, with Shift to the next one.
    a("nextTruck", "Next truck"),
    a("dashboard", "Dashboard"),
    a("hud", "Timing display"),
    a("fps", "FPS counter"),
    // The game's four View keys (MONSTER_EXE_ANALYSIS.md 11).
    a("viewLeft", "View Left"),
    a("viewRight", "View Right"),
    a("cameraUp", "View Forward"),
    a("cameraDown", "View Back"),
    a("map", "Map"),
    a("mapZoomIn", "Map zoom in"),
    a("mapZoomOut", "Map zoom out"),
    a("names", "Names"),
    a("finder", "Finder"),
    a("dragBeams", "Drag beam lines"),
    a("headlights", "Headlights"),
    a("crashDamage", "Crash Damage"),
    a("pause", "Pause"),
    a("chat", "Chat"),
    // Not one of the game's: in a headset, makes where the head is the driving position.
    a("recenter", "Recentre VR view"),
];

/// The default keys of an action (`DEFAULT_BINDINGS`).
pub fn default_keys(id: &str) -> &'static [&'static str] {
    match id {
        "accelerate" => &["ArrowUp", "KeyW"],
        "brake" => &["ArrowDown", "KeyS"],
        "left" => &["ArrowLeft", "KeyA"],
        "right" => &["ArrowRight", "KeyD"],
        "shiftUp" => &["KeyQ", "PageUp"],
        "shiftDown" => &["KeyZ", "PageDown"],
        "handbrake" => &["KeyB"],
        "driveMode" => &["KeyR"],
        "helicopter" => &["KeyH"],
        // The game's own key is S, which is Brake here (WASD).
        "autoStage" => &["KeyT"],
        "horn" => &["Space"],
        "yeehaw" => &["KeyY"],
        "camera" => &["KeyV"],
        // The game's own K.
        "nextTruck" => &["KeyK"],
        "dashboard" => &["KeyG"],
        "hud" => &["KeyO"],
        "fps" => &["KeyU"],
        // The game's Insert and Delete.
        "viewLeft" => &["Insert"],
        "viewRight" => &["Delete"],
        // Held: the chase camera tilts (cameras.rs `CAMERA_PITCH_RATE`), as the game's keypad minus and plus.
        "cameraUp" => &["Minus", "NumpadSubtract"],
        "cameraDown" => &["Equal", "NumpadAdd"],
        "map" => &["Tab", "KeyM"],
        "mapZoomIn" => &["BracketRight"],
        "mapZoomOut" => &["BracketLeft"],
        "names" => &["KeyN"],
        "finder" => &["KeyF"],
        "dragBeams" => &["KeyI"],
        "headlights" => &["KeyL"],
        "crashDamage" => &["KeyX"],
        "pause" => &["Escape", "KeyP"],
        "chat" => &["Enter", "NumpadEnter"],
        "recenter" => &["KeyC"],
        _ => &[],
    }
}

/// The bindings in force: every action's codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bindings(pub BTreeMap<&'static str, Vec<String>>);

impl Bindings {
    /// The codes of `id` (empty for an unknown action).
    pub fn keys(&self, id: &str) -> &[String] {
        self.0.get(id).map(|v| v.as_slice()).unwrap_or(&[])
    }
    /// Whether `code` is one of `id`'s keys.
    pub fn is(&self, id: &str, code: &str) -> bool {
        self.keys(id).iter().any(|c| c == code)
    }
}

/// The defaults with the player's changes on top; unknown actions and empty lists are ignored (`mergeBindings`).
pub fn merge_bindings(saved: Option<&BTreeMap<String, Vec<String>>>) -> Bindings {
    let mut merged = BTreeMap::new();
    for action in ACTIONS {
        let codes = saved.and_then(|s| s.get(action.id)).filter(|c| !c.is_empty());
        merged.insert(
            action.id,
            match codes {
                Some(c) => c.clone(),
                None => default_keys(action.id).iter().map(|c| c.to_string()).collect(),
            },
        );
    }
    Bindings(merged)
}

/// The action already using `code`, other than `except`, or None (`conflictFor`).
pub fn conflict_for(bindings: &Bindings, code: &str, except: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|a| a.id != except && bindings.is(a.id, code)).map(|a| a.id)
}

/// A readable name for a key code: "KeyW" is "W", "ArrowUp" is "Up Arrow" (`codeLabel`).
pub fn code_label(code: &str) -> String {
    if let Some(r) = code.strip_prefix("Key") {
        return r.to_string();
    }
    if let Some(r) = code.strip_prefix("Digit") {
        return r.to_string();
    }
    if let Some(r) = code.strip_prefix("Arrow") {
        return format!("{r} Arrow");
    }
    if let Some(r) = code.strip_prefix("Numpad") {
        return format!("Numpad {r}");
    }
    // "PageUp" is "Page Up": a space between a lower case letter and the capital after it.
    let mut out = String::with_capacity(code.len() + 4);
    let mut prev_lower = false;
    for ch in code.chars() {
        if prev_lower && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        prev_lower = ch.is_ascii_lowercase();
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/bindings.test.mjs
    #[test]
    fn defaults_overrides_and_bad_saved_data() {
        let m = merge_bindings(None);
        assert_eq!(m.keys("accelerate"), ["ArrowUp", "KeyW"]);
        assert_eq!(m.keys("horn"), ["Space"]);
        assert_eq!(m.keys("camera"), ["KeyV"]);
        assert_eq!(m.keys("nextTruck"), ["KeyK"]);
        let mut saved = BTreeMap::new();
        saved.insert("accelerate".to_string(), vec!["KeyI".to_string()]);
        assert_eq!(merge_bindings(Some(&saved)).keys("accelerate"), ["KeyI"]);
        saved.insert("accelerate".to_string(), vec![]);
        saved.insert("bogus".to_string(), vec!["KeyZ".to_string()]);
        let m = merge_bindings(Some(&saved));
        assert_eq!(m.keys("accelerate"), default_keys("accelerate"));
        assert_eq!(m.0.len(), ACTIONS.len());
    }

    #[test]
    fn k_is_the_camera_key_alone_and_chat_is_enter() {
        let b = merge_bindings(None);
        assert_eq!(conflict_for(&b, "KeyK", "nextTruck"), None);
        assert!(!ACTIONS.iter().any(|a| a.id == "teamChat"));
        let mut saved = BTreeMap::new();
        saved.insert("teamChat".to_string(), vec!["KeyK".to_string()]);
        assert!(!merge_bindings(Some(&saved)).0.contains_key("teamChat"));
        assert_eq!(b.keys("chat"), ["Enter", "NumpadEnter"]);
    }

    #[test]
    fn conflicts_and_labels() {
        let b = merge_bindings(None);
        assert_eq!(conflict_for(&b, "KeyW", "brake"), Some("accelerate"));
        assert_eq!(conflict_for(&b, "KeyW", "accelerate"), None);
        assert_eq!(code_label("KeyW"), "W");
        assert_eq!(code_label("ArrowUp"), "Up Arrow");
        assert_eq!(code_label("PageUp"), "Page Up");
    }
}
