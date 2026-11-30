//! The menus' sound, ported from OpenMTM2 `src/audio/menu-music.js` and the pure part of `src/audio/menu-sounds.js`.
//!
//! The start and menu music is SOUND\SPLASH.WAV from MUSIC.POD, with the loop points in its KLP. It plays under the
//! menus and stops for a race; while the jukebox plays in its place it is silent. The interface sounds are UI.POD's:
//! an ordinary button says CONOPTUP when pressed, a button may name its own sound (or "none"), and the pointer coming
//! onto a button says MOUSEON. The bitmap menus call `play_menu_sound` with those.

use crate::mixer::{Bus, Mixer, PlayOptions, VoiceId};
use crate::settings::SoundSettings;

/// The menus' music.
pub const MENU_MUSIC: &str = "SPLASH";
/// A button pressed, unless it names its own sound.
pub const PRESS_SOUND: &str = "CONOPTUP";
pub const PRESS_GAIN: f64 = 0.6;
/// The pointer coming onto a button.
pub const HOVER_SOUND: &str = "MOUSEON";
pub const HOVER_GAIN: f64 = 0.35;

/// Play a menu sound, unless muted or the button's sound is "none" (`playMenuSound`).
pub fn play_menu_sound(mixer: &mut dyn Mixer, settings: &SoundSettings, name: &str, gain: f64) -> Option<VoiceId> {
    if settings.volumes.muted || name.is_empty() || name == "none" {
        return None;
    }
    mixer.play(name, &PlayOptions::gain(gain))
}

/// The menus' music loop (`createMenuMusic`).
#[derive(Debug, Clone)]
pub struct MenuMusic {
    sample: String,
    voice: Option<VoiceId>,
    wanted: bool,
}

impl Default for MenuMusic {
    fn default() -> Self {
        MenuMusic::new(MENU_MUSIC)
    }
}

impl MenuMusic {
    pub fn new(sample: &str) -> MenuMusic {
        MenuMusic { sample: sample.to_string(), voice: None, wanted: false }
    }

    /// Whether it may play: the switch, not muted, the music's level above 0, the jukebox not playing in its place.
    fn allowed(settings: &SoundSettings, jukebox_on: bool) -> bool {
        settings.menu_music && !settings.volumes.muted && settings.volumes.music > 0.0 && !jukebox_on
    }

    fn begin(&mut self, mixer: &mut dyn Mixer) {
        self.voice = mixer.play(&self.sample, &PlayOptions::looped(0.8).bus(Bus::Music));
    }

    fn stop_voice(&mut self, mixer: &mut dyn Mixer) {
        if let Some(v) = self.voice.take() {
            mixer.stop(v);
        }
    }

    pub fn start(&mut self, mixer: &mut dyn Mixer, settings: &SoundSettings, jukebox_on: bool) {
        self.wanted = true;
        if self.voice.is_some() || !Self::allowed(settings, jukebox_on) {
            return;
        }
        self.begin(mixer);
    }

    pub fn stop(&mut self, mixer: &mut dyn Mixer) {
        self.wanted = false;
        self.stop_voice(mixer);
    }

    /// The options changed (volume, mute, the switch) or the jukebox started or stopped: start or stop to match.
    pub fn refresh(&mut self, mixer: &mut dyn Mixer, settings: &SoundSettings, jukebox_on: bool) {
        let allowed = Self::allowed(settings, jukebox_on);
        if self.wanted && allowed && self.voice.is_none() {
            self.begin(mixer);
        } else if !allowed && self.voice.is_some() {
            self.stop_voice(mixer);
        }
    }

    /// The mounted PODs changed: the old loop stops and its sample is read again if it is still wanted.
    pub fn reload(&mut self, mixer: &mut dyn Mixer, settings: &SoundSettings, jukebox_on: bool) {
        let old = self.voice.take();
        if self.wanted && Self::allowed(settings, jukebox_on) {
            self.begin(mixer);
        }
        if let Some(v) = old {
            mixer.stop(v);
        }
    }

    pub fn playing(&self) -> bool {
        self.voice.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;

    #[test]
    fn menu_music_loops_splash_on_the_music_bus() {
        let mut m = RecordingMixer::new();
        let s = SoundSettings::default();
        let mut music = MenuMusic::default();
        music.start(&mut m, &s, false);
        let p = m.plays[0].clone();
        assert_eq!((p.name.as_str(), p.options.looped, p.options.gain, p.options.bus), ("SPLASH", true, 0.8, Bus::Music));
        music.stop(&mut m);
        assert!(!m.playing(p.id));
    }

    #[test]
    fn reload_starts_the_loop_again() {
        let mut m = RecordingMixer::new();
        let s = SoundSettings::default();
        let mut music = MenuMusic::default();
        music.start(&mut m, &s, false);
        music.reload(&mut m, &s, false);
        assert_eq!(m.names(), ["SPLASH", "SPLASH"]);
        assert!(!m.playing(m.plays[0].id));
        assert!(m.playing(m.plays[1].id));
    }

    #[test]
    fn menu_sounds_honor_mute() {
        let mut m = RecordingMixer::new();
        let mut s = SoundSettings::default();
        play_menu_sound(&mut m, &s, PRESS_SOUND, PRESS_GAIN);
        play_menu_sound(&mut m, &s, "TRACK", 0.7);
        play_menu_sound(&mut m, &s, "none", 0.7);
        s.volumes.muted = true;
        play_menu_sound(&mut m, &s, "GOOFF", 0.6);
        let got: Vec<(String, f64)> = m.plays.iter().map(|p| (p.name.clone(), p.options.gain)).collect();
        assert_eq!(got, [("CONOPTUP".to_string(), 0.6), ("TRACK".to_string(), 0.7)]);
    }

    #[test]
    fn silent_while_the_jukebox_plays() {
        let mut m = RecordingMixer::new();
        let s = SoundSettings::default();
        let mut music = MenuMusic::default();
        music.start(&mut m, &s, true);
        assert!(m.plays.is_empty());
        music.refresh(&mut m, &s, false);
        assert_eq!(m.names(), ["SPLASH"]);
        music.refresh(&mut m, &s, true);
        assert!(!music.playing());
    }
}
