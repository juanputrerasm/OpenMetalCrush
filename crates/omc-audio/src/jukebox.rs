//! The jukebox's player, ported from OpenMTM2 `src/audio/jukebox.js`: the mounted music (omc-assets `jukebox_list`)
//! played piece after piece on the music channel, in the player's order (omc-rules `jukebox`), round the list without
//! end. It plays on the menus' mixer untagged, so it goes on through the menus and the races alike; while it is on,
//! the menus' music and the tracks' music are left silent (`menu::MenuMusic`, `world`).
//!
//! A piece plays once from start to end: a WAV whole, its KLP loop points unused; an OGG or MP3 that replaces it; a
//! tracker module as rendered up to its end or its loop point, raised as the tracks raise one (`MOD_MUSIC_GAIN`).
//!
//! The JS waits on promises (the list, the decoding, the piece's end); here the list is handed in, decoding is at once,
//! and `update` (once a frame) notices a piece's end and goes on to the next. Its listeners become `take_changed`
//! (save the state, refresh a dialog) and `take_active` (the game's music yields or comes back).

use crate::mixer::{Bus, Mixer, PlayOptions, VoiceId};
use omc_rules::jukebox::{next_playable, ordered_entries, save_jukebox, JukeboxState};
use omc_rules::world_sounds::MOD_MUSIC_GAIN;
use std::collections::HashSet;

/// What a piece is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    Sound,
    Mod,
}

/// A piece of the mounted music: its id ("sound:FARM", "mod:METAL") and stem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JukeboxItem {
    pub id: String,
    pub kind: PieceKind,
    pub stem: String,
}

/// The jukebox as a dialog shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct JukeboxStatus {
    pub on: bool,
    pub paused: bool,
    pub current: Option<String>,
    /// Seconds into the piece.
    pub position: f64,
    pub duration: Option<f64>,
    pub skip: Vec<String>,
}

pub struct Jukebox {
    state: JukeboxState,
    list: Vec<JukeboxItem>,
    paused: bool,
    failures: usize,
    voice: Option<VoiceId>,
    offset: f64,
    duration: Option<f64>,
    changed: bool,
    active: Option<bool>,
}

impl Jukebox {
    /// The jukebox with its kept state and the mounted music.
    pub fn new(state: JukeboxState, list: Vec<JukeboxItem>) -> Jukebox {
        Jukebox { state, list, paused: false, failures: 0, voice: None, offset: 0.0, duration: None, changed: false, active: None }
    }

    fn changed(&mut self) {
        self.changed = true;
    }

    /// The music in the player's order.
    pub fn list(&self) -> Vec<&JukeboxItem> {
        let ids: Vec<String> = self.list.iter().map(|e| e.id.clone()).collect();
        ordered_entries(&ids, &self.state.order).iter().filter_map(|id| self.list.iter().find(|e| &e.id == id)).collect()
    }

    fn ids(&self) -> Vec<String> {
        self.list().into_iter().map(|e| e.id.clone()).collect()
    }

    fn skipped(&self) -> HashSet<String> {
        self.state.skip.iter().cloned().collect()
    }

    fn silence(&mut self, mixer: &mut dyn Mixer) {
        if let Some(v) = self.voice.take() {
            mixer.stop(v);
        }
    }

    /// Play `id` from `from` seconds, unless paused or off (then it waits for `resume` or `play`).
    fn start(&mut self, mixer: &mut dyn Mixer, id: Option<String>, from: f64) {
        self.silence(mixer);
        self.state.current = id.clone();
        self.offset = from;
        self.changed();
        let Some(id) = id else { return };
        if self.paused || !self.state.on {
            return;
        }
        let entry = self.list.iter().find(|e| e.id == id).cloned();
        let o = |gain: f64| PlayOptions { gain, bus: Bus::Music, offset_s: from, ..Default::default() };
        let voice = entry.and_then(|e| match e.kind {
            PieceKind::Sound => mixer.play(&e.stem, &o(1.0)),
            PieceKind::Mod => mixer.module_pcm(&e.stem).and_then(|p| mixer.play_pcm(p, &o(MOD_MUSIC_GAIN))),
        });
        match voice {
            Some(v) => {
                self.failures = 0;
                self.voice = Some(v);
                self.duration = mixer.duration(v);
            }
            None => {
                // A piece that does not play is passed over, once round the list at most.
                self.failures += 1;
                if self.failures < self.ids().len() {
                    self.advance(mixer, 1);
                } else {
                    self.stop(mixer);
                }
            }
        }
    }

    fn advance(&mut self, mixer: &mut dyn Mixer, step: i64) {
        let id = next_playable(&self.ids(), &self.skipped(), self.state.current.as_deref(), step);
        self.start(mixer, id, 0.0);
    }

    /// Where the piece is, seconds.
    fn position(&self, mixer: &dyn Mixer) -> f64 {
        self.voice.and_then(|v| mixer.position(v)).unwrap_or(self.offset)
    }

    /// Play `id`, or the piece it was on, or the first: the jukebox now stands in for the game's music.
    pub fn play(&mut self, mixer: &mut dyn Mixer, id: Option<&str>) {
        let (was, was_paused) = (self.state.on, self.paused);
        self.state.on = true;
        self.paused = false;
        self.failures = 0;
        if !was {
            self.active = Some(true);
        }
        // Play with nothing picked while paused: go on where it stopped.
        if id.is_none() && was && was_paused {
            let (current, offset) = (self.state.current.clone(), self.offset);
            return self.start(mixer, current, offset);
        }
        let all = self.ids();
        let skipped = self.skipped();
        let pick = match id {
            Some(i) => Some(i.to_string()),
            None => match &self.state.current {
                Some(c) if all.contains(c) && !skipped.contains(c) => Some(c.clone()),
                _ => next_playable(&all, &skipped, None, 1),
            },
        };
        self.start(mixer, pick, 0.0);
    }

    pub fn pause(&mut self, mixer: &mut dyn Mixer) {
        if !self.state.on || self.paused {
            return;
        }
        self.offset = self.position(mixer);
        self.paused = true;
        self.silence(mixer);
        self.changed();
    }

    pub fn resume(&mut self, mixer: &mut dyn Mixer) {
        if !self.state.on || !self.paused {
            return;
        }
        self.paused = false;
        let (current, offset) = (self.state.current.clone(), self.offset);
        self.start(mixer, current, offset);
    }

    pub fn stop(&mut self, mixer: &mut dyn Mixer) {
        let was = self.state.on;
        self.state.on = false;
        self.paused = false;
        self.offset = 0.0;
        self.silence(mixer);
        self.changed();
        if was {
            self.active = Some(false);
        }
    }

    pub fn next(&mut self, mixer: &mut dyn Mixer) {
        self.failures = 0;
        self.advance(mixer, 1);
    }

    pub fn previous(&mut self, mixer: &mut dyn Mixer) {
        self.failures = 0;
        self.advance(mixer, -1);
    }

    /// The player's order, as ids.
    pub fn set_order(&mut self, order: Vec<String>) {
        self.state.order = order;
        self.changed();
    }

    /// Leave a piece out of the playing, or put it back.
    pub fn set_skipped(&mut self, mixer: &mut dyn Mixer, id: &str, skip: bool) {
        if skip {
            if !self.state.skip.iter().any(|s| s == id) {
                self.state.skip.push(id.to_string());
            }
        } else {
            self.state.skip.retain(|s| s != id);
        }
        self.changed();
        if skip && self.state.current.as_deref() == Some(id) && self.state.on && !self.paused {
            self.advance(mixer, 1);
        }
    }

    /// The mounted archives changed: the music listed again; a piece no longer there gives way to the next.
    pub fn reload(&mut self, mixer: &mut dyn Mixer, list: Vec<JukeboxItem>) {
        self.list = list;
        let all = self.ids();
        match &self.state.current {
            Some(c) if self.state.on && !all.contains(c) => self.advance(mixer, 1),
            _ => self.changed(),
        }
    }

    /// At start: play on where it was left, if it was on.
    pub fn resume_if_on(&mut self, mixer: &mut dyn Mixer) {
        if self.state.on {
            self.active = Some(true);
            let current = self.state.current.clone();
            self.start(mixer, current, 0.0);
        }
    }

    /// Once a frame: a piece that has ended gives way to the next.
    pub fn update(&mut self, mixer: &mut dyn Mixer) {
        if let Some(v) = self.voice {
            if !mixer.playing(v) {
                self.voice = None;
                self.offset = 0.0;
                self.advance(mixer, 1);
            }
        }
    }

    /// Whether it plays in place of the game's music.
    pub fn on(&self) -> bool {
        self.state.on
    }

    pub fn status(&self, mixer: &dyn Mixer) -> JukeboxStatus {
        JukeboxStatus {
            on: self.state.on,
            paused: self.paused,
            current: self.state.current.clone(),
            position: self.position(mixer),
            duration: if self.voice.is_some() { self.duration } else { None },
            skip: self.state.skip.clone(),
        }
    }

    pub fn state(&self) -> &JukeboxState {
        &self.state
    }

    /// The state to keep, as OpenMTM2's JSON.
    pub fn save_text(&self) -> String {
        save_jukebox(&self.state)
    }

    /// Whether anything changed since the last call (the listeners' call).
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Whether the jukebox started (true) or stopped (false) standing in for the game's music since the last call.
    pub fn take_active(&mut self) -> Option<bool> {
        self.active.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;

    fn items() -> Vec<JukeboxItem> {
        ["FARM", "BREAK", "SURF"].iter().map(|s| JukeboxItem { id: format!("sound:{s}"), kind: PieceKind::Sound, stem: s.to_string() }).chain([JukeboxItem { id: "mod:METAL".into(), kind: PieceKind::Mod, stem: "METAL".into() }]).collect()
    }

    #[test]
    fn plays_round_the_list_on_the_music_bus() {
        let mut m = RecordingMixer::new();
        let mut j = Jukebox::new(JukeboxState::default(), items());
        j.play(&mut m, None);
        assert_eq!(j.take_active(), Some(true));
        assert!(j.on());
        let p = m.plays.last().unwrap().clone();
        assert_eq!((p.name.as_str(), p.options.bus, p.options.looped), ("FARM", Bus::Music, false));
        m.end(p.id);
        j.update(&mut m);
        assert_eq!(m.plays.last().unwrap().name, "BREAK");
        j.set_skipped(&mut m, "sound:SURF", true);
        j.next(&mut m);
        let last = m.plays.last().unwrap();
        assert_eq!((last.name.as_str(), last.options.gain), ("<pcm>", MOD_MUSIC_GAIN), "the module, raised");
        j.next(&mut m);
        assert_eq!(m.plays.last().unwrap().name, "FARM", "round the list");
        j.previous(&mut m);
        assert_eq!(j.status(&m).current.as_deref(), Some("mod:METAL"));
        j.stop(&mut m);
        assert_eq!(j.take_active(), Some(false));
        assert!(m.live.is_empty());
        assert!(j.take_changed());
    }

    #[test]
    fn pause_and_resume_where_it_was() {
        let mut m = RecordingMixer::new();
        let mut j = Jukebox::new(JukeboxState::default(), items());
        j.play(&mut m, Some("sound:BREAK"));
        j.pause(&mut m);
        assert!(m.live.is_empty());
        assert!(j.status(&m).paused);
        j.play(&mut m, None);
        assert_eq!(m.plays.last().unwrap().name, "BREAK");
    }

    #[test]
    fn a_missing_piece_is_passed_over_once_round() {
        let mut m = RecordingMixer::new();
        m.missing.insert("FARM".into());
        let mut j = Jukebox::new(JukeboxState::default(), items());
        j.play(&mut m, None);
        assert_eq!(m.plays.last().unwrap().name, "BREAK");
        let mut all = RecordingMixer::new();
        for s in ["FARM", "BREAK", "SURF", "METAL"] {
            all.missing.insert(s.into());
        }
        let mut k = Jukebox::new(JukeboxState::default(), items());
        k.play(&mut all, None);
        assert!(!k.on(), "nothing plays: it stops");
    }

    #[test]
    fn the_saved_order_and_resume_at_start() {
        let mut m = RecordingMixer::new();
        let state = JukeboxState { on: true, order: vec!["sound:SURF".into()], skip: vec![], current: Some("sound:BREAK".into()) };
        let mut j = Jukebox::new(state, items());
        assert_eq!(j.list()[0].id, "sound:SURF");
        j.resume_if_on(&mut m);
        assert_eq!(m.plays.last().unwrap().name, "BREAK");
        assert!(j.save_text().contains("\"on\":true"));
        j.reload(&mut m, items().into_iter().filter(|e| e.stem != "BREAK").collect());
        assert_eq!(m.plays.last().unwrap().name, "SURF", "a piece no longer mounted gives way to the first");
    }
}
