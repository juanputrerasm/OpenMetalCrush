//! The menus' sound and the launch's videos, ported from OpenMTM2 `src/app/menu-audio.js` (`startMenuAudio`: one mixer
//! for the menus and the races, the jukebox resumed, the menu music started), `src/audio/menu-sounds.js` (the buttons'
//! sounds the bitmap menus name), `src/audio/menu-music.js` (omc-audio `menu::MenuMusic`), the start videos of
//! `src/app/main.js` (EXTRAS.INI `StartScene`, before the first screen, when Options keeps them on; a key or a click
//! skips one, Escape the rest, ui/video-player.js) and the jukebox dialog's side of `src/ui/jukebox-dialog.js`.
//!
//! The mixer is made once, when the menus open, and handed to each race (`App.audio.sound`) and back, so the jukebox
//! plays on across them; the menu music stops for a race and starts again after it. In the hidden runs the mixer is on
//! kira's mock backend (nothing is heard) and no video plays.

use crate::race_audio::GameSound;
use crate::video::{InstallVideos, VideoRun};
use omc_assets::pod_set::PodSet;
use omc_audio::menu::{play_menu_sound, MenuMusic};
use omc_audio::mixer::{Mixer, PlayOptions, VoiceId};
use omc_audio::settings::SoundSettings;
use omc_rules::catalog::Catalog;
use omc_rules::settings::Settings;
use omc_ui::panels::jukebox::{JukeboxCommand, JukeboxRow, JukeboxView};
use std::path::PathBuf;

pub struct MenuSound {
    /// The one mixer; `None` while a race holds it.
    sound: Option<GameSound>,
    music: MenuMusic,
    /// A sound looped while its screen shows (the Winner's Circle's crowd).
    looped: Option<(&'static str, Option<VoiceId>)>,
    videos: Option<VideoRun>,
    /// The install's folder, for its videos.
    install: Option<PathBuf>,
    applied: Option<SoundSettings>,
}

/// The install folder the archives were mounted from: `--install`, Options' folder, or the default one.
pub fn install_folder(settings: &Settings) -> Option<PathBuf> {
    Some(crate::game_folder::game_folder(&settings.mounts))
}

/// The jukebox's list as the dialog shows it: `STEM.EXT`, its format, and "Menus" and the tracks that play it.
fn jukebox_rows(vfs: &PodSet, catalog: &Catalog) -> Vec<JukeboxRow> {
    use omc_assets::jukebox_list::{build_jukebox_list, JukeboxKind, JukeboxTrack};
    let tracks: Vec<JukeboxTrack> = catalog
        .tracks
        .iter()
        .map(|t| JukeboxTrack { path: t.path.clone(), name: t.name.clone(), game: Some(t.game.clone()), scope: t.scope.clone(), level: (!t.level.is_empty()).then(|| t.level.clone()) })
        .collect();
    build_jukebox_list(vfs, &tracks)
        .into_iter()
        .map(|e| {
            let format = if e.kind == JukeboxKind::Mod { "MOD".to_string() } else { e.format.to_uppercase() };
            let mut uses: Vec<String> = if e.menu { vec!["Menus".into()] } else { Vec::new() };
            uses.extend(e.tracks.iter().cloned());
            JukeboxRow { id: e.id, name: format!("{}.{format}", e.stem), format, uses: uses.join(", ") }
        })
        .collect()
}

impl MenuSound {
    /// The mixer for the mounted archives (`startMenuAudio`); `quiet` for the hidden runs.
    pub fn new(vfs: &PodSet, catalog: &Catalog, settings: &Settings, quiet: bool, install: Option<PathBuf>) -> MenuSound {
        let s = SoundSettings::from(settings);
        let mut sound = GameSound::new(Some(vfs.clone()), s, quiet);
        sound.jukebox_rows = jukebox_rows(vfs, catalog);
        MenuSound {
            sound: Some(sound),
            music: MenuMusic::default(),
            looped: None,
            videos: None,
            install: if quiet { None } else { install },
            applied: Some(s),
        }
    }

    /// The start videos the install has, when Options keeps them on (main.js); true when one is up.
    pub fn start_intro(&mut self, settings: &Settings) -> bool {
        if settings.intro_videos {
            if let Some(folder) = &self.install {
                let paths = InstallVideos::read(folder).intro();
                if !paths.is_empty() {
                    self.videos = Some(VideoRun::new(paths));
                }
            }
        }
        self.videos.is_some()
    }

    pub fn video_playing(&self) -> bool {
        self.videos.is_some()
    }

    /// A key, a click or (`escape`) Escape while a video plays.
    pub fn video_key(&mut self, escape: bool) {
        if let Some(v) = self.videos.as_mut() {
            v.key(escape);
        }
    }

    /// Ends the start videos at once (OMC's own: in the headset the menus hang on a pane, `crate::vr_pane`, which shows
    /// no videos).
    pub fn stop_videos(&mut self, renderer: &mut omc_render::Renderer) {
        if let (Some(v), Some(sound)) = (self.videos.as_mut(), self.sound.as_mut()) {
            v.stop(renderer, &mut sound.audio);
        }
        self.videos = None;
    }

    /// The video's frame; false once the run is over (the menus and their music start then).
    pub fn video_frame(&mut self, renderer: &mut omc_render::Renderer, pad_down: bool) -> bool {
        let (Some(v), Some(sound)) = (self.videos.as_mut(), self.sound.as_mut()) else {
            self.videos = None;
            return false;
        };
        v.pad(pad_down);
        if v.frame(renderer, &mut sound.audio, pad_down) {
            return true;
        }
        self.videos = None;
        false
    }

    /// The menus are up: their music plays (`menuMusic.start`).
    /// The mounted archives changed (ui/pod-refresh.js): the sounds read from the new ones, the menu music's loop
    /// started again (`menuMusic.reload`) and the jukebox's list read again (`jukebox.reload`).
    pub fn reload(&mut self, vfs: &PodSet, catalog: &Catalog) {
        let Some(s) = self.sound.as_mut() else { return };
        s.audio.set_source(Box::new(crate::race_audio::PodSounds(vfs.clone())));
        s.jukebox_rows = jukebox_rows(vfs, catalog);
        match s.jukebox.as_mut() {
            Some(j) => j.reload(&mut s.audio, crate::race_audio::jukebox_items(vfs)),
            None => s.jukebox = Some(omc_audio::jukebox::Jukebox::new(Default::default(), crate::race_audio::jukebox_items(vfs))),
        }
        let on = s.jukebox_on();
        self.music.reload(&mut s.audio, &s.settings, on);
    }

    pub fn start_music(&mut self) {
        if let Some(s) = self.sound.as_mut() {
            let on = s.jukebox_on();
            self.music.start(&mut s.audio, &s.settings, on);
        }
    }

    /// One menus frame: the options' levels put to use, the jukebox's turn, the music started or stopped to match, the
    /// buttons' sounds played, and the screen's loop (`looped`) kept going or stopped.
    pub fn frame(&mut self, settings: &Settings, sounds: &[(&'static str, f32)], looped: Option<&'static str>) {
        let Some(s) = self.sound.as_mut() else { return };
        let now = SoundSettings::from(settings);
        if self.applied != Some(now) {
            self.applied = Some(now);
            s.settings = now;
            s.audio.set_volumes(now.volumes);
        }
        s.jukebox_tick();
        let jukebox = s.jukebox_on();
        self.music.refresh(&mut s.audio, &s.settings, jukebox);
        for (name, gain) in sounds {
            play_menu_sound(&mut s.audio, &s.settings, name, *gain as f64);
        }
        let want = looped.filter(|_| !s.settings.volumes.muted);
        if self.looped.map(|l| l.0) != want {
            if let Some((_, Some(v))) = self.looped.take() {
                s.audio.stop(v);
            }
            self.looped = want.map(|name| (name, s.audio.play(name, &PlayOptions::looped(1.0))));
        }
    }

    /// A race starts: the menus' music and loop stop and the mixer goes to the race (race.js).
    pub fn take_for_race(&mut self) -> Option<GameSound> {
        let mut s = self.sound.take()?;
        self.music.stop(&mut s.audio);
        if let Some((_, Some(v))) = self.looped.take() {
            s.audio.stop(v);
        }
        Some(s)
    }

    /// The race is over: the mixer back, the music again.
    pub fn give_back(&mut self, sound: Option<GameSound>) {
        if let Some(s) = sound {
            self.sound = Some(s);
        }
        self.start_music();
    }

    /// The install's folder, for a race's result videos.
    pub fn install(&self) -> Option<PathBuf> {
        self.install.clone()
    }

    pub fn jukebox_view(&self) -> Option<JukeboxView> {
        jukebox_view(self.sound.as_ref()?)
    }

    pub fn jukebox_command(&mut self, c: JukeboxCommand) {
        if let Some(s) = self.sound.as_mut() {
            jukebox_command(s, c);
        }
    }
}

/// What the jukebox dialog shows (`jukebox.list`, `status`), in the player's order.
pub fn jukebox_view(s: &GameSound) -> Option<JukeboxView> {
    let j = s.jukebox.as_ref()?;
    let st = j.status(&s.audio);
    let rows = j.list().iter().filter_map(|item| s.jukebox_rows.iter().find(|r| r.id == item.id).cloned()).collect();
    Some(JukeboxView { rows, on: st.on, paused: st.paused, current: st.current, position: st.position, duration: st.duration, skip: st.skip })
}

/// A button of the jukebox dialog, on the mixer's jukebox.
pub fn jukebox_command(s: &mut GameSound, c: JukeboxCommand) {
    let Some(j) = s.jukebox.as_mut() else { return };
    let a: &mut dyn Mixer = &mut s.audio;
    match c {
        JukeboxCommand::Play(id) => j.play(a, id.as_deref()),
        JukeboxCommand::Pause => j.pause(a),
        JukeboxCommand::Stop => j.stop(a),
        JukeboxCommand::Next => j.next(a),
        JukeboxCommand::Previous => j.previous(a),
        JukeboxCommand::SetOrder(order) => j.set_order(order),
        JukeboxCommand::SetSkipped(id, skip) => j.set_skipped(a, &id, skip),
    }
}

/// A race's side of the jukebox dialog (the pause's Options): what it shows before the panels' pass, and its buttons
/// after it, on the race's mixer.
pub fn race_jukebox(shell: &mut crate::panels::Shell, sound: Option<&mut GameSound>, actions: &[omc_ui::panels::PanelAction]) {
    let Some(s) = sound else { return };
    for a in actions {
        if let omc_ui::panels::PanelAction::JukeboxCommand(c) = a {
            jukebox_command(s, c.clone());
        }
    }
    if let Some(ui) = shell.ui.as_mut().filter(|u| u.jukebox.is_open()) {
        ui.jukebox.view = jukebox_view(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stock install's music, on the mock backend: the menu music starts, a race takes the mixer and gives it back.
    #[test]
    fn music_and_the_race_hand_over() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let folder = PathBuf::from(home).join("games/mtm2");
        // Only with a game folder: without a POD.INI the install mounts the default list and finds nothing.
        if omc_assets::install::find_case_insensitive(&folder, "POD.INI").is_none() {
            return;
        }
        let Ok(install) = omc_assets::install::mount_install(&folder) else { return };
        let catalog = omc_assets::catalog::build_catalog(&install.pods);
        let settings = Settings::default();
        let mut m = MenuSound::new(&install.pods, &catalog, &settings, true, None);
        assert!(!m.start_intro(&settings), "no video in a quiet run");
        m.start_music();
        m.frame(&settings, &[("CONOPTUP", 0.6)], Some("CROWD"));
        assert!(m.looped.is_some());
        let s = m.take_for_race();
        assert!(s.is_some() && m.looped.is_none() && m.jukebox_view().is_none());
        m.give_back(s);
        let view = m.jukebox_view().expect("the jukebox");
        assert!(!view.on);
        assert!(view.rows.iter().any(|r| r.uses.contains("Menus")), "SPLASH is the menus'");
    }
}
