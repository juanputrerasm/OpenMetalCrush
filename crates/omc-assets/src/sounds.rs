//! The sound's files, ported from OpenMTM2 `src/worker/sound-file.js` (`findSound`, `soundStem`, `namedExtension`),
//! the asset worker's `sound`, `ambience` and `mod` calls (`src/worker/asset-worker.js`) and the sound objects of
//! `src/worker/track-build.js` (`soundObjects`).
//!
//! A sound is found by STEM, probing `SOUND\<stem>.OGG`, then `.MP3`, then the game's own `SOUND\<stem>.WAV`, each
//! through every mounted archive, so a POD that adds `SOUND\FARM.OGG` replaces that track's music. A file whose bytes
//! are not the format its name says is passed over. The `.KLP` loop points stay the WAV's stem's, counted in the
//! file's own samples.

use crate::pod_set::PodSet;
use omc_rules::sound_model::{lenient_klp, KlpLoop};
use openphotex::audio::probe::{audio_sample_rate, detect_audio_format, AudioFormat};
use openphotex::mtm::sit::{MtmSit, BOX_MOVING};
use openphotex::mtm::sound::{parse_klp, parse_mtm_ambient_sounds, MtmAmbientSounds};
use openphotex::pod::pod_path_title;

/// The order replacements are looked for in: OGG loops without gaps, MP3 next, the game's WAV last.
pub const SOUND_EXTENSIONS: [&str; 3] = ["OGG", "MP3", "WAV"];

/// A sound's name as the game writes it ("farm.wav", "HORN", "music\\x.ogg") to the stem looked up: "FARM".
pub fn sound_stem(name: &str) -> String {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_uppercase();
    for ext in [".WAV", ".MP3", ".OGG"] {
        if let Some(stem) = base.strip_suffix(ext) {
            return stem.to_string();
        }
    }
    base
}

/// The extension a name gives explicitly when it is a replacement format ("ROCK.MP3" -> "MP3"), else None. Community
/// Patch 4 plays exactly the music file the .LVL names (docs/CP4_EXE_ANALYSIS.md 8).
pub fn named_extension(name: &str) -> Option<&'static str> {
    let upper = name.to_ascii_uppercase();
    if upper.ends_with(".MP3") {
        Some("MP3")
    } else if upper.ends_with(".OGG") {
        Some("OGG")
    } else {
        None
    }
}

fn format_name(f: AudioFormat) -> &'static str {
    match f {
        AudioFormat::Wav => "wav",
        AudioFormat::Ogg => "ogg",
        AudioFormat::Mp3 => "mp3",
    }
}

/// A sound file found: its bytes, format ("wav", "ogg", "mp3"), extension and the rate it was made at.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundSound {
    pub bytes: Vec<u8>,
    pub format: &'static str,
    pub extension: &'static str,
    pub source_rate: Option<u32>,
}

/// The first usable file for a stem (`findSound`): `only` one extension, or `prefer` one first.
pub fn find_sound(vfs: &PodSet, stem: &str, only: Option<&str>, prefer: Option<&str>) -> Option<FoundSound> {
    let mut order: Vec<&'static str> = Vec::new();
    match (only, prefer) {
        (Some(o), _) => order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| e.eq_ignore_ascii_case(o))),
        (None, Some(p)) => {
            order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| e.eq_ignore_ascii_case(p)));
            order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| !e.eq_ignore_ascii_case(p)));
        }
        (None, None) => order.extend(SOUND_EXTENSIONS),
    }
    for extension in order {
        let Ok(Some(bytes)) = vfs.read(&format!("SOUND\\{stem}.{extension}")) else { continue };
        let Some(format) = detect_audio_format(&bytes).map(format_name) else { continue };
        if !format.eq_ignore_ascii_case(extension) {
            continue;
        }
        let source_rate = audio_sample_rate(&bytes);
        return Some(FoundSound { bytes, format, extension, source_rate });
    }
    None
}

/// A stem's `.KLP` first loop (`SOUND\<stem>.KLP`, read strictly, else leniently as ACCEL3B.KLP needs).
pub fn klp_loop(vfs: &PodSet, stem: &str) -> Option<KlpLoop> {
    let bytes = vfs.read(&format!("SOUND\\{stem}.KLP")).ok().flatten()?;
    match parse_klp(&bytes) {
        Some(klp) => klp.loops.first().map(|l| KlpLoop { start: l.start, end: l.end }),
        None => lenient_klp(&bytes),
    }
}

/// The asset worker's `sound`: the file for a name as the game writes it and its loop; `only_wav` asks for the game's
/// own file when a replacement does not decode.
pub fn sound(vfs: &PodSet, name: &str, only_wav: bool) -> Option<(FoundSound, Option<KlpLoop>)> {
    let stem = sound_stem(name);
    if stem.is_empty() || !stem.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) {
        return None;
    }
    let found = find_sound(vfs, &stem, only_wav.then_some("WAV"), named_extension(name))?;
    Some((found, klp_loop(vfs, &stem)))
}

/// A tracker module's bytes (`MUSIC\<stem>.MOD`, else `SOUND\<stem>.MOD`), the asset worker's `mod`.
pub fn module_bytes(vfs: &PodSet, name: &str) -> Option<Vec<u8>> {
    let stem = pod_path_title(name).to_ascii_uppercase();
    let stem = stem.strip_suffix(".MOD").unwrap_or(&stem).to_string();
    if stem.is_empty() || !stem.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c)) {
        return None;
    }
    vfs.read(&format!("MUSIC\\{stem}.MOD")).ok().flatten().or_else(|| vfs.read(&format!("SOUND\\{stem}.MOD")).ok().flatten())
}

/// A level's ambient sounds (`DATA\SOUNDnnn.TXT`), the asset worker's `ambience`.
pub fn ambience(vfs: &PodSet, number: i64) -> Option<MtmAmbientSounds> {
    let bytes = vfs.read(&format!("DATA\\SOUND{number:03}.TXT")).ok().flatten()?;
    Some(parse_mtm_ambient_sounds(&bytes))
}

/// An object that makes a sound of its own (SIT "@sound effect entries", second name): a train's rumble, a crossing's
/// bell, a stand's crowd. Moving ones carry on from the poses the sim sends.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundObject {
    pub sit_index: i64,
    pub position_ft: [f64; 3],
    pub sound: String,
    pub moving: bool,
    pub train: bool,
    pub model: String,
    /// A Community Patch 4 waterfall's loop (cp4-falls.js `fallSoundObjects`): its volume and hearing (1 to 2), heard
    /// to the engine's sound range (12.7); None for a SIT object's.
    pub fall: Option<(f64, f64)>,
}

/// What a race's sound needs of its track.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackSounds {
    pub objects: Vec<SoundObject>,
    /// The SIT's ambient sound number (`DATA\SOUNDnnn.TXT`).
    pub ambient: Option<i64>,
}

/// The track's sound objects and ambient number (track-build.js `soundObjects`).
pub fn track_sounds(sit: &MtmSit) -> TrackSounds {
    let mut objects = Vec::new();
    for (i, b) in sit.boxes.iter().enumerate() {
        let (Some(Some(sound)), Some(pos)) = (&b.loop_sound, b.position_ft) else { continue };
        if sound.is_empty() {
            continue;
        }
        objects.push(SoundObject {
            sit_index: i as i64,
            position_ft: pos,
            sound: sound.clone(),
            moving: b.box_type == 10.0 || b.box_type == BOX_MOVING,
            train: b.box_type == 10.0,
            model: if b.model_name.is_empty() { String::new() } else { pod_path_title(&b.model_name) },
            fall: None,
        });
    }
    TrackSounds { objects, ambient: sit.ambient_sound.map(|n| n as i64) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pod_set::{BytesSource, Mount};
    use openphotex::pod::{parse_pod, write_pod1, Pod1Entry};

    fn vfs(files: &[(&str, Vec<u8>)]) -> PodSet {
        let list: Vec<_> = files.iter().map(|(n, d)| Pod1Entry { name: n, data: d, palette_name: None }).collect();
        let bytes = write_pod1("SOUNDS", &list).unwrap();
        PodSet::new(vec![Mount { name: "SOUNDS".into(), archive: parse_pod(&bytes).unwrap(), family: None, game: None, source: Box::new(BytesSource(bytes)) }])
    }
    fn le32(n: u32) -> [u8; 4] {
        n.to_le_bytes()
    }
    fn wav() -> Vec<u8> {
        let mut b = b"RIFF".to_vec();
        b.extend(le32(36));
        b.extend(b"WAVEfmt ");
        b.extend(le32(16));
        b.extend([1, 0, 1, 0]);
        b.extend(le32(22050));
        b.extend(le32(44100));
        b.extend([2, 0, 16, 0]);
        b
    }
    fn ogg() -> Vec<u8> {
        let mut b = b"OggS".to_vec();
        b.extend([0, 2]);
        b.extend([0u8; 20]);
        b.extend([1, 30, 1]);
        b.extend(b"vorbis");
        b.extend([0, 0, 0, 0, 2]);
        b.extend(le32(44100));
        b.extend([0u8; 15]);
        b
    }
    fn mp3() -> Vec<u8> {
        vec![0xff, 0xfb, 0x94, 0x64, 0, 0, 0, 0]
    }

    #[test]
    fn ogg_then_mp3_then_the_wav() {
        let all = vfs(&[("SOUND\\FARM.OGG", ogg()), ("SOUND\\FARM.MP3", mp3()), ("SOUND\\FARM.WAV", wav())]);
        let f = find_sound(&all, "FARM", None, None).unwrap();
        assert_eq!((f.format, f.source_rate), ("ogg", Some(44100)));
        let m = find_sound(&vfs(&[("SOUND\\FARM.MP3", mp3()), ("SOUND\\FARM.WAV", wav())]), "FARM", None, None).unwrap();
        assert_eq!((m.format, m.source_rate), ("mp3", Some(48000)));
        let w = find_sound(&vfs(&[("SOUND\\FARM.WAV", wav())]), "FARM", None, None).unwrap();
        assert_eq!((w.format, w.extension, w.source_rate), ("wav", "WAV", Some(22050)));
        assert!(find_sound(&vfs(&[("SOUND\\X.WAV", wav())]), "FARM", None, None).is_none());
        // Only the WAV skips the replacements.
        let ow = vfs(&[("SOUND\\FARM.OGG", ogg()), ("SOUND\\FARM.WAV", wav())]);
        assert_eq!(find_sound(&ow, "FARM", Some("WAV"), None).unwrap().format, "wav");
    }

    #[test]
    fn a_file_that_is_not_what_its_name_says_is_passed_over_and_a_named_format_comes_first() {
        let fake = vfs(&[("SOUND\\FARM.OGG", wav()), ("SOUND\\FARM.MP3", vec![1, 2, 3, 4]), ("SOUND\\FARM.WAV", wav())]);
        assert_eq!(find_sound(&fake, "FARM", None, None).unwrap().extension, "WAV");
        let all = vfs(&[("SOUND\\ROCK.OGG", ogg()), ("SOUND\\ROCK.MP3", mp3()), ("SOUND\\ROCK.WAV", wav())]);
        assert_eq!(find_sound(&all, "ROCK", None, named_extension("ROCK.MP3")).unwrap().format, "mp3");
        assert_eq!(find_sound(&all, "ROCK", None, named_extension("ROCK.WAV")).unwrap().format, "ogg");
    }

    #[test]
    fn klp_loop_points_count_the_files_own_samples() {
        use omc_rules::sound_model::{loop_seconds, Region};
        let klp = Some(KlpLoop { start: 11025.0, end: Some(22050.0) });
        assert_eq!(loop_seconds(klp, 2.0, Some(22050.0), 48000.0), Some(Region { start: 0.5, end: 1.0 }));
        assert_eq!(loop_seconds(klp, 2.0, None, 22050.0), Some(Region { start: 0.5, end: 1.0 }));
        assert_eq!(loop_seconds(Some(KlpLoop { start: 22050.0, end: None }), 2.0, Some(22050.0), 44100.0), Some(Region { start: 1.0, end: 2.0 }));
        assert_eq!(loop_seconds(None, 2.0, Some(22050.0), 44100.0), None);
        assert_eq!(loop_seconds(Some(KlpLoop { start: 0.0, end: Some(90000.0) }), 2.0, Some(22050.0), 44100.0), None);
    }

    #[test]
    fn the_installs_engine_loops_and_ambience() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let folder = std::path::PathBuf::from(home).join("games/mtm2");
        let Ok(install) = crate::install::mount_install(&folder) else { return };
        let (found, klp) = sound(&install.pods, "STARTIDL", false).expect("STARTIDL in Sound.POD");
        assert_eq!(found.format, "wav");
        assert!(found.source_rate.is_some());
        // ACCEL3B.KLP promises five loops and lists four: read leniently, it loops its tail.
        assert_eq!(sound(&install.pods, "ACCEL3B", false).unwrap().1.map(|l| l.start), Some(11828.0));
        let _ = klp;
        assert!(sound(&install.pods, "SPLASH", false).is_some(), "the menus' music in MUSIC.POD");
    }

    #[test]
    fn stems_and_named_extensions() {
        assert_eq!(sound_stem("farm.wav"), "FARM");
        assert_eq!(sound_stem("Farm.OGG"), "FARM");
        assert_eq!(sound_stem("horn.mp3"), "HORN");
        assert_eq!(sound_stem("SPLASH"), "SPLASH");
        assert_eq!(sound_stem("music\\x.ogg"), "X");
        assert_eq!(named_extension("ROCK.MP3"), Some("MP3"));
        assert_eq!(named_extension("sound\\rock.ogg"), Some("OGG"));
        assert_eq!(named_extension("ROCK.WAV"), None);
        assert_eq!(SOUND_EXTENSIONS, ["OGG", "MP3", "WAV"]);
    }
}
