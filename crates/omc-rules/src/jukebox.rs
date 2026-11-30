//! The jukebox's playlist, ported from OpenMTM2 `src/game/jukebox.js`: the mounted music (omc-assets `jukebox_list`)
//! in the player's own order, some pieces skipped, played one after another in the menus and in races in place of the
//! game's music (omc-audio `jukebox`).
//!
//! OpenMTM2 keeps it in the browser apart from the settings (`openmtm2.jukebox`); here it is the same JSON text, which
//! the app stores where it keeps the player's data. Pure: builds for wasm32.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// What the jukebox keeps: on (it plays in place of the game's music), the order, the skipped pieces, the last one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct JukeboxState {
    pub on: bool,
    pub order: Vec<String>,
    pub skip: Vec<String>,
    pub current: Option<String>,
}

/// The kept state from its JSON (`loadJukebox`): anything unreadable gives the default, values of the wrong kind are
/// dropped.
pub fn load_jukebox(text: &str) -> JukeboxState {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(if text.trim().is_empty() { "{}" } else { text }) else { return JukeboxState::default() };
    let ids = |key: &str| -> Vec<String> {
        v.get(key).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    JukeboxState { on: v.get("on") == Some(&serde_json::Value::Bool(true)), order: ids("order"), skip: ids("skip"), current: v.get("current").and_then(|c| c.as_str()).map(String::from) }
}

/// The state as JSON (`saveJukebox`).
pub fn save_jukebox(state: &JukeboxState) -> String {
    serde_json::to_string(state).unwrap_or_else(|_| "{}".into())
}

/// The mounted entries' ids in the saved order: those saved first, as saved, then the ones not saved yet, as listed
/// (`orderedEntries`, on ids).
pub fn ordered_entries(ids: &[String], order: &[String]) -> Vec<String> {
    let have: HashSet<&String> = ids.iter().collect();
    let mut out: Vec<String> = Vec::new();
    for id in order {
        if have.contains(id) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    for id in ids {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

/// `ids` with the one at `from` moved to `to` (clamped to the list).
pub fn move_entry(ids: &[String], from: usize, to: usize) -> Vec<String> {
    let mut out = ids.to_vec();
    if from >= out.len() {
        return out;
    }
    let moved = out.remove(from);
    let to = to.min(out.len());
    out.insert(to, moved);
    out
}

/// The pieces that play, in order.
pub fn jukebox_queue(ids: &[String], skipped: &HashSet<String>) -> Vec<String> {
    ids.iter().filter(|id| !skipped.contains(*id)).cloned().collect()
}

/// The piece after (`step` 1) or before (-1) `current` that is not skipped, round the list; the first one when
/// `current` is None or no longer listed; None when every piece is skipped.
pub fn next_playable(ids: &[String], skipped: &HashSet<String>, current: Option<&str>, step: i64) -> Option<String> {
    let queue = jukebox_queue(ids, skipped);
    let first = queue.first()?.clone();
    let Some(at) = current.and_then(|c| ids.iter().position(|id| id == c)) else { return Some(first) };
    let n = ids.len() as i64;
    for k in 1..=n {
        let id = &ids[((at as i64 + step * k) % n + n) as usize % n as usize];
        if !skipped.contains(id) {
            return Some(id.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_saved_order_first() {
        let entries = v(&["sound:SPLASH", "sound:FARM", "mod:METAL", "sound:BREAK"]);
        assert_eq!(ordered_entries(&entries, &v(&["mod:METAL", "sound:GONE", "sound:SPLASH"])), v(&["mod:METAL", "sound:SPLASH", "sound:FARM", "sound:BREAK"]));
        assert_eq!(move_entry(&v(&["a", "b", "c"]), 2, 0), v(&["c", "a", "b"]));
        assert_eq!(move_entry(&v(&["a", "b", "c"]), 0, 1), v(&["b", "a", "c"]));
        assert_eq!(move_entry(&v(&["a", "b", "c"]), 0, 9), v(&["b", "c", "a"]));
    }

    #[test]
    fn plays_in_order_past_the_skipped() {
        let ids = v(&["a", "b", "c", "d"]);
        let skipped: HashSet<String> = ["b".to_string()].into();
        assert_eq!(next_playable(&ids, &skipped, Some("a"), 1).as_deref(), Some("c"));
        assert_eq!(next_playable(&ids, &skipped, Some("d"), 1).as_deref(), Some("a"));
        assert_eq!(next_playable(&ids, &skipped, Some("c"), -1).as_deref(), Some("a"));
        assert_eq!(next_playable(&ids, &skipped, Some("a"), -1).as_deref(), Some("d"));
        assert_eq!(next_playable(&ids, &skipped, None, 1).as_deref(), Some("a"));
        assert_eq!(next_playable(&ids, &skipped, Some("zz"), 1).as_deref(), Some("a"));
        let all: HashSet<String> = ids.iter().cloned().collect();
        assert_eq!(next_playable(&ids, &all, Some("a"), 1), None);
        assert_eq!(jukebox_queue(&ids, &skipped), v(&["a", "c", "d"]));
    }

    #[test]
    fn kept_as_json() {
        let s = JukeboxState { on: true, order: v(&["a", "b"]), skip: v(&["b"]), current: Some("a".into()) };
        assert_eq!(load_jukebox(&save_jukebox(&s)), s);
        assert_eq!(load_jukebox("not json"), JukeboxState::default());
        assert_eq!(load_jukebox(r#"{"on":1,"order":["x",3],"current":5}"#), JukeboxState { on: false, order: v(&["x"]), skip: vec![], current: None });
    }
}
