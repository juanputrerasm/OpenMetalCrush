//! The sound's files, ported from OpenMTM2 `src/worker/sound-file.js` (`findSound`, `soundStem`, `namedExtension`),
//! the asset worker's `sound`, `ambience` and `mod` calls (`src/worker/asset-worker.js`) and the sound objects of
//! `src/worker/track-build.js` (`soundObjects`).
//!
//! A sound is found by STEM, probing `SOUND\<stem>.OGG`, then `.MP3`, then the game's own `SOUND\<stem>.WAV`, each
//! through every mounted archive, so a POD that adds `SOUND\FARM.OGG` replaces that track's music. A file whose bytes
//! are not the format its name says is passed over. The `.KLP` loop points stay the WAV's stem's, counted in the
//! file's own samples.

use crate::pod_set::{Hit, Mount, PodSet};
use omc_rules::settings::SoundPreference;
use omc_rules::sound_model::{lenient_klp, KlpLoop};
use openphotex::audio::probe::{audio_sample_rate, detect_audio_format, AudioFormat};
use openphotex::mtm::sit::{MtmSit, BOX_MOVING};
use openphotex::mtm::sound::{parse_klp, parse_mtm_ambient_sounds, MtmAmbientSounds};
use openphotex::pod::pod_path_title;

/// The order replacements are looked for in: OGG loops without gaps, MP3 next, the game's WAV last.
pub const SOUND_EXTENSIONS: [&str; 3] = ["OGG", "MP3", "WAV"];

/// MTM2's own songs, which many community tracks name as their music, and OpenMTM2's stand-in for each, a song in
/// the free pack's OMUSIC.POD (sound-file.js `SONG_STAND_INS`, v0.8.0). When no mounted archive has the song, the
/// stand-in plays. ROCKX shares the pack's first race song.
pub const SONG_STAND_INS: [(&str, &str); 8] =
    [("FARM", "OMFARM"), ("BREAK", "OMBREAK"), ("ROCKX", "OMSONG1"), ("SURF", "OMSURF"), ("VOODOO", "OMVOODOO"), ("GRAVEX", "OMGRAVEX"), ("SCRAP", "OMSCRAP"), ("AZTEC", "OMAZTEC")];

/// `songStandIn`: the stand-in for a classic song's stem, any case.
pub fn song_stand_in(stem: &str) -> Option<&'static str> {
    SONG_STAND_INS.iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)).map(|(_, i)| *i)
}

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

/// A source hint is used only to resolve ambiguous filenames. It never
/// classifies an archive, renames entries, or prevents any sound being found.
/// Untagged effect-only add-ons keep POD priority. An explicit game folder or
/// a single relevant motor recording is enough to prefer a source in Auto.
fn source_rank(m: &Mount, evo: bool) -> u8 {
    let has = |stem: &str| {
        let path = format!("SOUND/{stem}.WAV");
        m.archive.entries.iter().any(|e| e.normalized_name == path)
    };
    let evo_hint = m.game.as_deref().is_some_and(|g| g.starts_with("EVO"))
        || ["1000RPM", "2000RPM", "4000RPM", "I4_1000", "V6_1000", "V8_1000", "ENG_STOCK"].iter().any(|n| has(n));
    let mtm_hint = ["STARTIDL", "M1-2-M2", "ACCEL3B"].iter().any(|n| has(n));
    // Both or neither is neutral; only a clearly opposite source falls back.
    u8::from(if evo { mtm_hint && !evo_hint } else { evo_hint && !mtm_hint })
}

fn clip_hits<'a>(vfs: &'a PodSet, path: &str, evo: bool) -> Vec<Hit<'a>> {
    let mut hits = vfs.find_all(path);
    if hits.len() > 1 {
        hits.sort_by_key(|h| source_rank(h.mount, evo));
    }
    hits
}

fn loop_in(m: &Mount, stem: &str) -> Option<KlpLoop> {
    let path = format!("SOUND/{stem}.KLP");
    let entry = m.archive.entries.iter().find(|e| e.normalized_name == path)?;
    let bytes = m.source.read(entry).ok()?;
    loop_data(&bytes)
}

fn loop_data(bytes: &[u8]) -> Option<KlpLoop> {
    match parse_klp(bytes) {
        Some(klp) => klp.loops.first().map(|l| KlpLoop { start: l.start, end: l.end }),
        None => lenient_klp(bytes),
    }
}

/// Resolve any single clip. The EV2_ prefix is a request context and cache
/// identity, not a physical directory prefix or a complete-bank requirement.
fn resolve_clip(vfs: &PodSet, stem: &str, only: Option<&str>, prefer: Option<&str>, preference: SoundPreference) -> Option<(FoundSound, Option<KlpLoop>)> {
    let (qualified, raw) = stem.strip_prefix("EV2_").map_or((false, stem), |s| (true, s));
    let evo = match preference {
        SoundPreference::Auto => qualified,
        SoundPreference::Mtm => false,
        SoundPreference::Evo => true,
    };
    let mut order: Vec<&'static str> = Vec::new();
    match (only, prefer) {
        (Some(o), _) => order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| e.eq_ignore_ascii_case(o))),
        (None, Some(p)) => {
            order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| e.eq_ignore_ascii_case(p)));
            order.extend(SOUND_EXTENSIONS.iter().copied().filter(|e| !e.eq_ignore_ascii_case(p)));
        }
        (None, None) => order.extend(SOUND_EXTENSIONS),
    }
    // Explicit prefixed custom names remain valid. Otherwise every mounted
    // occurrence of the actual name is eligible, including other games.
    let names = if qualified { vec![stem, raw] } else { vec![raw] };
    for extension in order {
        for &name in &names {
            for hit in clip_hits(vfs, &format!("SOUND/{name}.{extension}"), evo) {
                let Ok(bytes) = hit.mount.source.read(hit.entry) else { continue };
                let Some(format) = detect_audio_format(&bytes).map(format_name) else { continue };
                if !format.eq_ignore_ascii_case(extension) { continue; }
                let source_rate = audio_sample_rate(&bytes);
                // Loop points belong to the selected sample. Preserve the
                // original separate loop-point overlay for unqualified sounds.
                let klp = loop_in(hit.mount, name)
                    .or_else(|| if !qualified { klp_loop(vfs, name) } else { None });
                return Some((FoundSound { bytes, format, extension, source_rate }, klp));
            }
        }
    }
    None
}

pub fn find_sound(vfs: &PodSet, stem: &str, only: Option<&str>, prefer: Option<&str>) -> Option<FoundSound> {
    resolve_clip(vfs, stem, only, prefer, SoundPreference::Auto).map(|(f, _)| f)
}

/// A stem's KLP first loop, for generic callers.
pub fn klp_loop(vfs: &PodSet, stem: &str) -> Option<KlpLoop> {
    vfs.read(&format!("SOUND/{stem}.KLP")).ok().flatten().and_then(|b| loop_data(&b))
}

/// Known equivalent effect names, tried only when the requested filename
/// cannot be played. No unrelated clip or synthesized stand-in is invented.
fn equivalents(stem: &str) -> &'static [&'static str] {
    match stem {
        "STARTIDL" => &["EV2_1000RPM", "EV2_ENG_IDLE3"],
        "M1-2-M2" => &["EV2_2000RPM", "EV2_ENG_STOCK"],
        "ACCEL3B" => &["EV2_4000RPM", "EV2_ENG_HIGH"],
        "EV2_1000RPM" | "EV2_I4_1000" | "EV2_V6_1000" | "EV2_V8_1000" => &["STARTIDL"],
        "EV2_2000RPM" => &["M1-2-M2"],
        "EV2_4000RPM" | "EV2_I4_5000" | "EV2_V6_5000" => &["ACCEL3B"],
        "CRASH1" => &["EV2_HIT-METAL1", "EV2_HIT-METAL2"],
        "EV2_HIT-METAL1" | "EV2_HIT-METAL2" => &["CRASH1"],
        "SUSPEN1" | "SUSPEN3" | "SUSPEN5" => &["EV2_SUSPENSION_03"],
        "SUSPEN6" => &["EV2_SUSPENSION_03_1"],
        "EV2_SUSPENSION_03" => &["SUSPEN5", "SUSPEN3", "SUSPEN1"],
        "EV2_SUSPENSION_03_1" => &["SUSPEN6", "SUSPEN5"],
        "SKID-C2" => &["EV2_SKID-C1", "EV2_SKID_01"],
        "SKID-D1" | "SKID-D2" | "SKID-D" | "SKID-G1" | "SKID-G2" | "SKID-G3"
        | "SPINROC1" | "SPINROC2" | "SPINROC3" => &["EV2_SPINDIR2"],
        "SPINICE" => &["EV2_GROUND_SNOW2"],
        "EV2_SKID-C1" | "EV2_SKID_01" => &["SKID-C2"],
        "EV2_SPINDIR2" => &["SKID-D1", "SKID-D2"],
        "EV2_GROUND_SNOW2" => &["SPINICE"],
        "SPLASH1" => &["EV2_WATER_SPLASH_01"],
        "EV2_WATER_SPLASH_01" => &["SPLASH1"],
        "WTR-ABV1" => &["EV2_WATER-WADING_01"],
        "EV2_WATER-WADING_01" => &["WTR-ABV1"],
        "BRIDGE1" => &["EV2_DRIVE-BRIDGE"],
        "EV2_DRIVE-BRIDGE" => &["BRIDGE1"],
        "HORN" | "HORN1" => &["EV2_TRUCK-HORN"],
        "EV2_TRUCK-HORN" => &["HORN", "HORN1"],
        _ => &[],
    }
}

pub fn sound_with_preference(vfs: &PodSet, name: &str, only_wav: bool, preference: SoundPreference) -> Option<(FoundSound, Option<KlpLoop>)> {
    if name.trim().is_empty() { return None; }
    let stem = sound_stem(name);
    if stem.is_empty() || stem == "NULL" || !stem.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) { return None; }
    let only = only_wav.then_some("WAV");
    if let Some(found) = resolve_clip(vfs, &stem, only, named_extension(name), preference) { return Some(found); }
    for alias in equivalents(&stem) {
        if let Some(found) = resolve_clip(vfs, alias, only, None, preference) { return Some(found); }
    }
    let stand_in = song_stand_in(&stem).filter(|_| !only_wav)?;
    resolve_clip(vfs, stand_in, None, None, preference)
}

/// Automatic source preference for asset and test callers.
pub fn sound(vfs: &PodSet, name: &str, only_wav: bool) -> Option<(FoundSound, Option<KlpLoop>)> {
    sound_with_preference(vfs, name, only_wav, SoundPreference::Auto)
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
    #[test]
    fn optional_profiles_and_partial_effects_without_bank_detection() {
        let stock = [
            ("SOUND\\1000RPM.WAV", wav()),
            ("SOUND\\2000RPM.WAV", wav()),
            ("SOUND\\4000RPM.WAV", wav()),
            ("SOUND\\SKID_01.WAV", wav()),
            ("SOUND\\VORTEC_IDLE_LOOP02.WAV", wav()),
            ("SOUND\\2NDGEAR.WAV", wav()),
        ];
        let bank = vfs(&stock);
        assert!(bank.find("SOUND/2NDGEAR.WAV").is_some());
        assert!(bank.find("SOUND/EV2_2NDGEAR.WAV").is_none());
        assert!(sound(&bank, "EV2_2NDGEAR", false).is_some());
        for kind in [3, 6, 7, 8, 0] {
            let s = evo2_engine_sounds(&bank, kind).unwrap();
            assert_eq!(s.idle.as_deref(), Some("EV2_1000RPM"));
            assert_eq!(s.run.as_deref(), Some("EV2_2000RPM"));
            assert_eq!(s.throttle.as_deref(), Some("EV2_4000RPM"));
        }
        let partial = vfs(&[("SOUND\\SKID_01.WAV", wav()), ("SOUND\\2000RPM.WAV", wav())]);
        assert!(sound(&partial, "EV2_SKID_01", false).is_some());
        // An equivalent clip does not count as the recording: a hit object then makes its type's sound.
        assert!(has_evo2_clip(&partial, "SKID_01") && !has_evo2_clip(&partial, "HIT-METAL3") && !has_evo2_clip(&partial, "1000RPM"));
        assert!(sound(&partial, "EV2_1000RPM", false).is_none());
        assert!(sound(&partial, "M1-2-M2", false).is_some());
        assert!(sound(&partial, "EV2_2000RPM", false).is_some());

        let extra = [
            ("SOUND\\I4_1000.WAV", wav()), ("SOUND\\I4_5000.WAV", wav()),
            ("SOUND\\V6_1000.WAV", wav()), ("SOUND\\V6_5000.WAV", wav()),
            ("SOUND\\V8_1000.WAV", wav()),
        ];
        let mut enhanced = stock.to_vec();
        enhanced.extend(extra);
        let enhanced = vfs(&enhanced);
        for (kind, low, high) in [(3, "EV2_I4_1000", "EV2_I4_5000"), (6, "EV2_V6_1000", "EV2_V6_5000"), (7, "EV2_V6_1000", "EV2_V6_5000"), (8, "EV2_V8_1000", "EV2_4000RPM")] {
            let s = evo2_engine_sounds(&enhanced, kind).unwrap();
            assert_eq!(s.idle.as_deref(), Some(low));
            assert_eq!(s.throttle.as_deref(), Some(high));
        }
        let partial_i4 = vfs(&[("SOUND\\I4_1000.WAV", wav())]);
        let s = evo2_engine_sounds(&partial_i4, 3).unwrap();
        assert_eq!(s.idle.as_deref(), Some("EV2_I4_1000"));
        assert_eq!(s.run.as_deref(), Some("EV2_2000RPM"));
        assert_eq!(s.throttle.as_deref(), Some("EV2_4000RPM"));
    }

    #[test]
    fn duplicate_paths_keep_contextual_preferences_in_either_order() {
        let make = |name: &str, anchor: &str, payload: Vec<u8>| {
            let w = wav();
            let entries = [
                Pod1Entry { name: anchor, data: &w, palette_name: None },
                Pod1Entry { name: "SOUND\\2NDGEAR.WAV", data: &payload, palette_name: None },
            ];
            let bytes = write_pod1("neutral", &entries).unwrap();
            Mount { name: name.into(), archive: parse_pod(&bytes).unwrap(), family: None, game: None, source: Box::new(BytesSource(bytes)) }
        };
        let stock = wav();
        let mut evo = wav(); evo.extend([1, 2]);
        for reverse in [false, true] {
            let mut mounts = vec![make("SOUND.POD", "SOUND\\STARTIDL.WAV", stock.clone()), make("SOUND.POD", "SOUND\\1000RPM.WAV", evo.clone())];
            if reverse { mounts.reverse(); }
            let bank = PodSet::new(mounts);
            assert_eq!(sound(&bank, "2NDGEAR", false).unwrap().0.bytes, stock);
            assert_eq!(sound(&bank, "EV2_2NDGEAR", false).unwrap().0.bytes, evo);
            assert_eq!(sound_with_preference(&bank, "2NDGEAR", false, SoundPreference::Evo).unwrap().0.bytes, evo);
            assert_eq!(sound_with_preference(&bank, "EV2_2NDGEAR", false, SoundPreference::Mtm).unwrap().0.bytes, stock);
            assert!(sound(&bank, "DOESNOTEXIST", false).is_none());
        }
        let bank = PodSet::new(vec![make("ANY.POD", "SOUND\\1000RPM.WAV", evo.clone())]);
        assert_eq!(sound(&bank, "2NDGEAR", false).unwrap().0.bytes, evo);
        assert!(sound(&bank, "STARTIDL", false).is_some());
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
        // Only with a game folder: without a POD.INI the install mounts the default list and finds nothing.
        if crate::install::find_case_insensitive(&folder, "POD.INI").is_none() {
            return;
        }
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

    #[test]
    fn a_classic_song_no_archive_has_plays_its_stand_in() {
        assert_eq!(SONG_STAND_INS.map(|(s, _)| s), ["FARM", "BREAK", "ROCKX", "SURF", "VOODOO", "GRAVEX", "SCRAP", "AZTEC"]);
        assert_eq!(song_stand_in("farm"), Some("OMFARM"));
        assert_eq!(song_stand_in("rockx"), Some("OMSONG1"));
        assert_eq!(song_stand_in("OMFARM"), None);
        let v = vfs(&[("SOUND\\OMFARM.OGG", ogg())]);
        assert_eq!(sound(&v, "farm.wav", false).map(|(f, _)| f.format), Some("ogg"));
        assert!(sound(&v, "farm.wav", true).is_none());
        let own = vfs(&[("SOUND\\FARM.WAV", wav()), ("SOUND\\OMFARM.OGG", ogg())]);
        assert_eq!(sound(&own, "farm.wav", false).map(|(f, _)| f.format), Some("wav"));
    }
}

/// Whether a mounted archive has this recording under its own name (no equivalents).
pub fn has_evo2_clip(vfs: &PodSet, stem: &str) -> bool {
    SOUND_EXTENSIONS.iter().any(|ext| vfs.find(&format!("SOUND/{stem}.{ext}")).is_some() || vfs.find(&format!("SOUND/EV2_{stem}.{ext}")).is_some())
}

/// Request the EVO engine profile, independently of which files are mounted.
/// Each optional enhanced recording is selected individually; the generic
/// RPM slots and all effects are resolved by the same per-sample fallback.
pub fn evo2_engine_sounds(vfs: &PodSet, kind: i32) -> Option<omc_rules::sound_model::EngineSounds> {
    let has = |stem: &str| has_evo2_clip(vfs, stem);
    let (low, high) = match kind {
        3 => ("I4_1000", Some("I4_5000")),
        6 | 7 => ("V6_1000", Some("V6_5000")),
        _ => ("V8_1000", None),
    };
    let low = if has(low) { low } else { "1000RPM" };
    let (mid, high) = if let Some(high) = high.filter(|s| has(s)) { (high, high) } else { ("2000RPM", "4000RPM") };
    Some(omc_rules::sound_model::EngineSounds {
        idle: Some(format!("EV2_{low}")),
        run: Some(format!("EV2_{mid}")),
        throttle: Some(format!("EV2_{high}")),
        second_gear: Some("EV2_2NDGEAR".into()),
        third_gear: Some("EV2_3RDGEAR".into()),
    })
}
