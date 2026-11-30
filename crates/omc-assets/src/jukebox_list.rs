//! The jukebox's music, ported from OpenMTM2 `src/worker/jukebox-list.js`: every piece of music the mounted archives
//! hold, each once.
//!
//! - The menus' music, SOUND\SPLASH (omc-audio `menu`).
//! - The music each MTM1 and MTM2 track's level names (the LVL's music line): a WAV with its KLP loop points, an OGG
//!   or MP3 that replaces one (`crate::sounds`), or a tracker module (`.MOD`).
//! - Every sound in a music archive (an archive whose name says MUSIC, as the game's MUSIC.POD), named by a level or
//!   not.
//! - Every tracker module in MUSIC\ or SOUND\.
//!
//! A sound is one piece of music by its stem: FARM.WAV and an add-on's FARM.OGG are one track, listed once. A module
//! and a sound are different files and may share a stem. The effects' own KLP loops are listed only when a level names
//! one as its music.

use crate::pod_set::PodSet;
use crate::sounds::{sound_stem, SOUND_EXTENSIONS};
use openphotex::mtm::sit::parse_mtm_lvl;
use openphotex::pod::pod_path_title;

/// The stem of the menus' music.
pub const MENU_MUSIC: &str = "SPLASH";

/// What a piece is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JukeboxKind {
    Sound,
    Mod,
}

impl JukeboxKind {
    fn tag(self) -> &'static str {
        match self {
            JukeboxKind::Sound => "sound",
            JukeboxKind::Mod => "mod",
        }
    }
}

/// A piece of music: `id` ("sound:FARM", "mod:METAL"), its stem, the format it plays in ("wav", "ogg", "mp3", "mod"),
/// whether the menus play it, and the tracks that name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JukeboxEntry {
    pub id: String,
    pub kind: JukeboxKind,
    pub stem: String,
    pub format: &'static str,
    pub menu: bool,
    pub tracks: Vec<String>,
}

/// A catalogue track, as the list reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JukeboxTrack {
    /// Its SIT, "WORLD\FARM.SIT".
    pub path: String,
    pub name: String,
    pub game: Option<String>,
    pub scope: Option<String>,
    /// Its level file, "FARM.LVL".
    pub level: Option<String>,
}

/// A jukebox entry's id.
pub fn jukebox_id(kind: JukeboxKind, stem: &str) -> String {
    format!("{}:{stem}", kind.tag())
}

fn mod_stem(name: &str) -> String {
    let t = pod_path_title(name).to_ascii_uppercase();
    t.strip_suffix(".MOD").unwrap_or(&t).to_string()
}

/// The music (`buildJukeboxList`): the menus' first, then the tracks' in catalogue order, then the rest of the music
/// archives, then the modules.
pub fn build_jukebox_list(vfs: &PodSet, tracks: &[JukeboxTrack]) -> Vec<JukeboxEntry> {
    let mut entries: Vec<JukeboxEntry> = Vec::new();
    let sound_format = |stem: &str| -> Option<&'static str> {
        SOUND_EXTENSIONS.iter().find(|e| vfs.find(&format!("SOUND\\{stem}.{e}")).is_some()).map(|e| match *e {
            "OGG" => "ogg",
            "MP3" => "mp3",
            _ => "wav",
        })
    };
    let has_module = |stem: &str| vfs.find(&format!("MUSIC\\{stem}.MOD")).is_some() || vfs.find(&format!("SOUND\\{stem}.MOD")).is_some();
    let mut add = |kind: JukeboxKind, stem: &str, menu: bool, track: Option<&str>| {
        if stem.is_empty() {
            return;
        }
        let id = jukebox_id(kind, stem);
        let at = match entries.iter().position(|e| e.id == id) {
            Some(at) => at,
            None => {
                let format = match kind {
                    JukeboxKind::Mod => has_module(stem).then_some("mod"),
                    JukeboxKind::Sound => sound_format(stem),
                };
                let Some(format) = format else { return };
                entries.push(JukeboxEntry { id, kind, stem: stem.to_string(), format, menu: false, tracks: Vec::new() });
                entries.len() - 1
            }
        };
        let e = &mut entries[at];
        if menu {
            e.menu = true;
        }
        if let Some(t) = track {
            if !e.tracks.iter().any(|x| x == t) {
                e.tracks.push(t.to_string());
            }
        }
    };

    add(JukeboxKind::Sound, MENU_MUSIC, true, None);

    // The tracks' music, as the level load finds their level.
    for track in tracks {
        if track.scope.as_deref().is_some_and(|s| s != "MTM") {
            continue;
        }
        if track.game.as_deref().is_some_and(|g| g != "MTM1" && g != "MTM2") {
            continue;
        }
        let title = pod_path_title(&track.path).to_ascii_uppercase();
        let stem = title.strip_suffix(".SIT").or_else(|| title.strip_suffix(".SI3")).unwrap_or(&title).to_string();
        let lvl_title = track.level.as_deref().map(pod_path_title).unwrap_or_else(|| format!("{stem}.LVL"));
        let bytes = vfs.read(&format!("LEVELS\\{lvl_title}")).ok().flatten().or_else(|| vfs.read(&format!("LEVELS\\{stem}.LVL")).ok().flatten());
        let Some(music) = bytes.and_then(|b| parse_mtm_lvl(&b)).and_then(|l| l.music_name).filter(|m| !m.is_empty()) else { continue };
        if music.to_ascii_lowercase().ends_with(".mod") {
            add(JukeboxKind::Mod, &mod_stem(&music), false, Some(&track.name));
        } else {
            add(JukeboxKind::Sound, &sound_stem(&music), false, Some(&track.name));
        }
    }

    // The rest of the music archives' sounds.
    for mount in vfs.mounts() {
        if !mount.name.to_ascii_lowercase().contains("music") {
            continue;
        }
        for entry in &mount.archive.entries {
            let path = &entry.normalized_name;
            let Some(rest) = path.strip_prefix("SOUND/") else { continue };
            if rest.contains('/') {
                continue;
            }
            for ext in [".WAV", ".OGG", ".MP3"] {
                if let Some(stem) = rest.strip_suffix(ext) {
                    if !stem.is_empty() {
                        add(JukeboxKind::Sound, stem, false, None);
                    }
                }
            }
        }
    }

    // Every tracker module.
    let modules: Vec<String> = vfs.list(&[".MOD"]).into_iter().map(|h| h.path).collect();
    for path in modules {
        let stem = path.strip_prefix("MUSIC/").or_else(|| path.strip_prefix("SOUND/")).and_then(|r| r.strip_suffix(".MOD"));
        if let Some(stem) = stem.filter(|s| !s.is_empty() && !s.contains('/')) {
            add(JukeboxKind::Mod, stem, false, None);
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod_set::{BytesSource, Mount};
    use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

    fn mount(name: &str, files: &[(&str, Vec<u8>)]) -> Mount {
        let list: Vec<_> = files.iter().map(|(n, d)| Pod1Entry { name: n, data: d, palette_name: None }).collect();
        let bytes = write_pod1(name, &list).unwrap();
        Mount { name: name.into(), archive: parse_pod(&bytes).unwrap(), family: None, game: None, source: Box::new(BytesSource(bytes)) }
    }

    /// A level whose music line (the 15th) names `music`.
    fn lvl(music: &str) -> Vec<u8> {
        let mut lines: Vec<String> = (0..14).map(|i| if i == 0 { "0".into() } else { format!("L{i}.RAW") }).collect();
        lines.push(music.into());
        lines.join("\n").into_bytes()
    }

    fn track(path: &str, name: &str, game: &str, level: &str) -> JukeboxTrack {
        JukeboxTrack { path: path.into(), name: name.into(), game: Some(game.into()), scope: None, level: Some(level.into()) }
    }

    #[test]
    fn menus_tracks_archives_and_modules_each_once() {
        let one = || vec![1u8];
        let vfs = PodSet::new(vec![
            mount("ADDON.POD", &[("SOUND\\FARM.OGG", one()), ("LEVELS\\NEW.LVL", lvl("farm.wav")), ("LEVELS\\ODD.LVL", lvl("metal.mod"))]),
            mount("MUSIC.POD", &[("SOUND\\SPLASH.WAV", one()), ("SOUND\\SPLASH.KLP", one()), ("SOUND\\FARM.WAV", one()), ("SOUND\\FARM.KLP", one()), ("SOUND\\BREAK.WAV", one())]),
            mount("LEVELS.POD", &[("LEVELS\\FARM.LVL", lvl("FARM.WAV")), ("LEVELS\\RUMBLE.LVL", lvl("engine.wav"))]),
            mount("SOUND.POD", &[("SOUND\\ENGINE.WAV", one()), ("SOUND\\ENGINE.KLP", one()), ("SOUND\\IDLE.WAV", one()), ("SOUND\\IDLE.KLP", one())]),
            mount("GAME.POD", &[("MUSIC\\METAL.MOD", one()), ("MUSIC\\GRUNGE.MOD", one())]),
        ]);
        let mut cpr = track("WORLD\\CPR.SIT", "Speedway", "CPR", "FARM.LVL");
        cpr.scope = Some("CPR".into());
        let tracks = [
            track("WORLD\\FARM.SIT", "Farm", "MTM2", "FARM.LVL"),
            track("WORLD\\NEW.SIT", "New", "MTM2", "NEW.LVL"),
            track("WORLD\\RUMBLE.SIT", "Rumble", "MTM2", "RUMBLE.LVL"),
            track("WORLD\\ODD.SIT", "Odd", "MTM1", "ODD.LVL"),
            cpr,
        ];
        let list = build_jukebox_list(&vfs, &tracks);
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["sound:SPLASH", "sound:FARM", "sound:ENGINE", "mod:METAL", "sound:BREAK", "mod:GRUNGE"]);
        let by = |id: &str| list.iter().find(|e| e.id == id).unwrap();
        assert!(by("sound:SPLASH").menu);
        assert_eq!(by("sound:FARM").tracks, ["Farm", "New"]);
        assert_eq!(by("sound:FARM").format, "ogg");
        assert_eq!(by("mod:METAL").format, "mod");
        assert!(!list.iter().any(|e| e.id == "sound:IDLE"));
    }
}
