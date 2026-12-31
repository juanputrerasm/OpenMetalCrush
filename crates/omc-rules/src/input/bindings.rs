//! Keyboard bindings, ported from OpenMTM2 `src/game/input/bindings.js`: each action maps to the key codes that trigger
//! it. Codes are the W3C `KeyboardEvent.code` names ("KeyW", "ArrowUp"), which winit's `KeyCode` also follows. The
//! options keep only what the player changed (`settings.bindings`).

use std::collections::BTreeMap;

/// Presentation-only groups shared by both input settings pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionGroup {
    Driving,
    Camera,
    Miscellaneous,
    Multiplayer,
}

impl ActionGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Driving => "Driving Controls",
            Self::Camera => "Camera Controls",
            Self::Miscellaneous => "Miscellaneous Controls",
            Self::Multiplayer => "Multiplayer & Chat",
        }
    }
}

/// An action, its display label and group. IDs remain stable in saved bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    pub group: ActionGroup,
}

const fn a(id: &'static str, label: &'static str, group: ActionGroup) -> Action {
    Action { id, label, group }
}

use ActionGroup::{Camera, Driving, Miscellaneous, Multiplayer};

/// Display order for both input pages; custom patch groups by purpose.
pub const ACTIONS: &[Action] = &[
    a("accelerate", "Accelerate", Driving),
    a("brake", "Brake", Driving),
    a("left", "Turn Left", Driving),
    a("right", "Turn Right", Driving),
    a("shiftUp", "Shift Up", Driving),
    a("shiftDown", "Shift Down", Driving),
    a("handbrake", "Emergency Brake", Driving),
    // Held, for the imported extensions (`truck.action`): what it does is theirs to say.
    a("extra", "Extension Action", Driving),
    a("driveMode", "Drive Mode", Driving),

    a("viewLeft", "Camera Left", Camera),
    a("viewRight", "Camera Right", Camera),
    a("cameraUp", "Camera Up", Camera),
    a("cameraDown", "Camera Down", Camera),
    a("zoomIn", "Camera Distance In", Camera),
    a("zoomOut", "Camera Distance Out", Camera),
    a("fovZoomIn", "Camera FOV Zoom In", Camera),
    a("fovZoomOut", "Camera FOV Zoom Out", Camera),
    a("viewBackward", "Look Back", Camera),
    a("viewForward", "Look Forward", Camera),
    a("camera", "Camera", Camera),
    a("recenterCamera", "Recenter Camera", Camera),
    a("nextTruck", "Next truck", Camera),
    a("dashboard", "Dashboard", Camera),
    a("toggleMirror", "Toggle Rearview Mirror", Camera),
    a("recenter", "Recentre VR view", Camera),

    a("autoStage", "Auto Stage", Miscellaneous),
    a("horn", "Horn", Miscellaneous),
    a("headlights", "Headlights", Miscellaneous),
    a("helicopter", "Helicopter", Miscellaneous),
    a("crashDamage", "Crash Damage", Miscellaneous),
    a("yeehaw", "YeeHaw", Miscellaneous),
    a("hud", "Timing display", Miscellaneous),
    a("fps", "FPS counter", Miscellaneous),
    a("map", "Map", Miscellaneous),
    a("mapZoomIn", "Map zoom in", Miscellaneous),
    a("mapZoomOut", "Map zoom out", Miscellaneous),
    a("names", "Names", Miscellaneous),
    a("finder", "Finder", Miscellaneous),
    a("dragBeams", "Drag beam lines", Miscellaneous),
    a("pause", "Pause", Miscellaneous),

    a("chat", "Chat", Multiplayer),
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
        "extra" => &["KeyE"],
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
        "viewRight" => &["End"],
        "recenterCamera" => &["Delete"],
        "zoomIn" => &["NumpadMultiply"],
        "zoomOut" => &["NumpadDivide"],
        "fovZoomIn" => &["Shift+Equal", "Shift+NumpadAdd"],
        "fovZoomOut" => &["Shift+Minus", "Shift+NumpadSubtract"],
        // Held: the chase camera tilts (cameras.rs `CAMERA_PITCH_RATE`), as the game's keypad minus and plus.
        "cameraUp" => &["Minus", "NumpadSubtract"],
        "cameraDown" => &["Equal", "NumpadAdd"],
        "viewForward" => &["Home"],
        "viewBackward" => &["Backspace"],
        "toggleMirror" => &["KeyM"],
        "map" => &["Tab"],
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

pub const FOV_ACTIONS: [&str; 2] = ["fovZoomIn", "fovZoomOut"];

pub fn is_fov_action(id: &str) -> bool {
    FOV_ACTIONS.contains(&id)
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

    /// Shift is a modifier only for explicit FOV chords. Other held keys remain independent.
    pub fn shift_fov_uses(&self, code: &str) -> bool {
        FOV_ACTIONS.iter().any(|id| self.keys(id).iter().any(|c| c.strip_prefix("Shift+") == Some(code)))
    }
}

/// The defaults with the player's changes on top; unknown actions are ignored; empty lists explicitly unbind (`mergeBindings`).
pub fn merge_bindings(saved: Option<&BTreeMap<String, Vec<String>>>) -> Bindings {
    let mut merged = BTreeMap::new();
    for action in ACTIONS {
        let codes = saved.and_then(|s| s.get(action.id));
        // Migrate the old default Delete binding when introducing camera recenter.
        let codes = if action.id == "viewRight" && saved.and_then(|s| s.get("recenterCamera")).is_none() && codes.is_some_and(|c| c.len() == 1 && c[0] == "Delete") { None } else { codes };
        merged.insert(
            action.id,
            match codes {
                Some(c) => c.clone(),
                None => default_keys(action.id).iter().map(|c| c.to_string()).collect(),
            },
        );
    }
    // Old options saved every action, including the former Tab/M map default.
    // Preserve custom assignments of M; migrate only the old default map pair.
    if saved.and_then(|s| s.get("toggleMirror")).is_none() {
        if let Some(map) = merged.get_mut("map") {
            if map.len() == 2 && map.iter().any(|k| k == "Tab") && map.iter().any(|k| k == "KeyM") {
                map.retain(|k| k != "KeyM");
            }
        }
        if merged.iter().any(|(&id, keys)| id != "toggleMirror" && keys.iter().any(|k| k == "KeyM")) {
            merged.insert("toggleMirror", Vec::new());
        }
    }
    // New default keys must not steal a player's existing custom binding.
    for id in ["extra", "viewForward", "viewBackward", "zoomIn", "zoomOut"] {
        if saved.is_none_or(|s| !s.contains_key(id)) {
            let available: Vec<String> = merged[id].iter().filter(|key| {
                !merged.iter().any(|(&other, keys)| other != id && keys.contains(key))
            }).cloned().collect();
            merged.insert(id, available);
        }
    }
    // A new FOV chord may share the original tilt key, but must never take an unrelated
    // existing custom driving or menu key. Explicitly saved FOV bindings are respected.
    for id in FOV_ACTIONS {
        if saved.is_none_or(|s| !s.contains_key(id)) {
            let available: Vec<String> = merged[id].iter().filter(|code| {
                let base = code.strip_prefix("Shift+").unwrap_or(code);
                !merged.iter().any(|(&other, keys)| other != id && keys.iter().any(|key| {
                    key == *code || (!matches!(other, "cameraUp" | "cameraDown") && key == base)
                }))
            }).cloned().collect();
            merged.insert(id, available);
        }
    }
    Bindings(merged)
}

/// Edit one alternative binding without replacing its siblings. None appends a new
/// alternative; a selected slot replaces just that entry. Move the input
/// from its old action, preserving the old action's other alternatives.
pub fn edit_binding<T: Clone + Eq>(
    bindings: &mut BTreeMap<&'static str, Vec<T>>, action: &'static str, slot: Option<usize>, input: T,
) {
    if !bindings.contains_key(action) || slot.is_some_and(|i| i >= bindings[action].len()) {
        return;
    }
    for (&other, inputs) in bindings.iter_mut() {
        if other != action {
            inputs.retain(|v| v != &input);
        }
    }
    let inputs = bindings.get_mut(action).unwrap();
    if let Some(i) = slot {
        if inputs[i] == input { return; }
        if !inputs.contains(&input) {
            inputs[i] = input;
        }
    } else if !inputs.contains(&input) {
        inputs.push(input);
    }
}

/// The action already using `code`, other than `except`, or None (`conflictFor`).
pub fn conflict_for(bindings: &Bindings, code: &str, except: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|a| a.id != except && bindings.is(a.id, code)).map(|a| a.id)
}

/// A readable name for a key code: "KeyW" is "W", "ArrowUp" is "Up Arrow" (`codeLabel`).
pub fn code_label(code: &str) -> String {
    if let Some(base) = code.strip_prefix("Shift+") {
        let label = match base {
            "Equal" => "+".into(),
            "Minus" => "-".into(),
            _ => code_label(base),
        };
        return format!("Shift + {label}");
    }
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
        assert!(m.keys("accelerate").is_empty());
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
    fn mirror_defaults_and_old_map_migration() {
        let mut saved = BTreeMap::new();
        saved.insert("map".to_string(), vec!["Tab".into(), "KeyM".into()]);
        saved.insert("cameraUp".to_string(), vec!["Home".into()]);
        let b = merge_bindings(Some(&saved));
        assert_eq!(b.keys("map"), ["Tab"]);
        assert_eq!(b.keys("toggleMirror"), ["KeyM"]);
        assert_eq!(b.keys("cameraUp"), ["Home"]);
        saved.insert("horn".to_string(), vec!["KeyM".into()]);
        assert!(merge_bindings(Some(&saved)).keys("toggleMirror").is_empty());
        saved.insert("toggleMirror".to_string(), vec!["KeyJ".into()]);
        assert_eq!(merge_bindings(Some(&saved)).keys("toggleMirror"), ["KeyJ"]);
    }

    #[test]
    fn camera_rotation_and_direction_bindings_are_independent() {
        let defaults = merge_bindings(None);
        assert_eq!(defaults.keys("cameraUp"), ["Minus", "NumpadSubtract"]);
        assert_eq!(defaults.keys("cameraDown"), ["Equal", "NumpadAdd"]);
        assert_eq!(defaults.keys("viewForward"), ["Home"]);
        assert_eq!(defaults.keys("viewBackward"), ["Backspace"]);
        let mut saved = BTreeMap::new();
        saved.insert("cameraUp".into(), vec!["Home".into()]);
        let migrated = merge_bindings(Some(&saved));
        assert_eq!(migrated.keys("cameraUp"), ["Home"]);
        assert!(migrated.keys("viewForward").is_empty());
        assert_eq!(migrated.keys("viewBackward"), ["Backspace"]);
    }

    #[test]
    fn actions_have_unique_ids_and_contiguous_groups() {
        let mut seen = std::collections::BTreeSet::new();
        let mut groups = Vec::new();
        for action in ACTIONS {
            assert!(seen.insert(action.id));
            if groups.last() != Some(&action.group) {
                groups.push(action.group);
            }
        }
        assert_eq!(groups, [Driving, Camera, Miscellaneous, Multiplayer]);
    }

    #[test]
    fn shift_up_and_down_share_a_row_on_both_pages() {
        let keyboard: Vec<_> = ACTIONS.iter().filter(|a| a.group == Driving).map(|a| a.id).collect();
        assert_eq!(keyboard, ["accelerate", "brake", "left", "right", "shiftUp", "shiftDown", "handbrake", "extra", "driveMode"]);
        let pad_ids = super::super::pad_bindings::pad_actions();
        let gamepad: Vec<_> = pad_ids.into_iter().filter(|id| keyboard.contains(id)).collect();
        assert_eq!(gamepad, ["shiftUp", "shiftDown", "handbrake", "extra", "driveMode"]);
    }

    #[test]
    fn camera_controls_are_in_opposite_pairs_on_both_pages() {
        let expected = [
            "viewLeft", "viewRight", "cameraUp", "cameraDown",
            "zoomIn", "zoomOut", "fovZoomIn", "fovZoomOut", "viewBackward", "viewForward",
            "camera", "recenterCamera", "nextTruck", "dashboard",
            "toggleMirror", "recenter",
        ];
        let keyboard: Vec<_> = ACTIONS.iter().filter(|a| a.group == Camera).map(|a| a.id).collect();
        assert_eq!(keyboard, expected);
        let pad_ids = super::super::pad_bindings::pad_actions();
        let gamepad: Vec<_> = pad_ids.into_iter().filter(|id| keyboard.contains(id)).collect();
        assert_eq!(gamepad, expected);
        assert_eq!(ACTIONS.iter().find(|a| a.id == "autoStage").unwrap().group, Miscellaneous);
    }

    #[test]
    fn camera_zoom_defaults_never_steal_saved_keys() {
        let defaults = merge_bindings(None);
        assert_eq!(defaults.keys("zoomIn"), ["NumpadMultiply"]);
        assert_eq!(defaults.keys("zoomOut"), ["NumpadDivide"]);
        let mut saved = BTreeMap::new();
        saved.insert("handbrake".into(), vec!["NumpadMultiply".into()]);
        saved.insert("zoomOut".into(), vec!["KeyJ".into()]);
        let migrated = merge_bindings(Some(&saved));
        assert_eq!(migrated.keys("handbrake"), ["NumpadMultiply"]);
        assert!(migrated.keys("zoomIn").is_empty());
        assert_eq!(migrated.keys("zoomOut"), ["KeyJ"]);
        assert_eq!(migrated.0.len(), ACTIONS.len());
    }

    #[test]
    fn fov_defaults_are_independent_and_preserve_custom_bindings() {
        let b = merge_bindings(None);
        assert_eq!(b.keys("fovZoomIn"), ["Shift+Equal", "Shift+NumpadAdd"]);
        assert_eq!(b.keys("fovZoomOut"), ["Shift+Minus", "Shift+NumpadSubtract"]);
        assert_eq!(b.keys("zoomIn"), ["NumpadMultiply"]);
        assert!(b.shift_fov_uses("Equal"));
        assert!(!b.shift_fov_uses("KeyW"));
        let saved = BTreeMap::from([("handbrake".into(), vec!["Equal".into()]), ("fovZoomOut".into(), vec![])]);
        let b = merge_bindings(Some(&saved));
        assert_eq!(b.keys("fovZoomIn"), ["Shift+NumpadAdd"]);
        assert!(b.keys("fovZoomOut").is_empty());
    }

    #[test]
    fn fov_defaults_share_reversed_legacy_tilt_bindings() {
        let saved = BTreeMap::from([
            ("cameraUp".into(), vec!["NumpadAdd".into()]),
            ("cameraDown".into(), vec!["NumpadSubtract".into()]),
        ]);
        let b = merge_bindings(Some(&saved));
        assert_eq!(b.keys("cameraUp"), ["NumpadAdd"]);
        assert_eq!(b.keys("cameraDown"), ["NumpadSubtract"]);
        assert_eq!(b.keys("fovZoomIn"), ["Shift+Equal", "Shift+NumpadAdd"]);
        assert_eq!(b.keys("fovZoomOut"), ["Shift+Minus", "Shift+NumpadSubtract"]);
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
