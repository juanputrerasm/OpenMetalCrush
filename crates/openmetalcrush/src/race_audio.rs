//! The game's sound in the app, ported from the sound parts of OpenMTM2 `src/app/menu-audio.js` (one mixer for the
//! menus and the races, the jukebox resumed at start) and `src/ui/screens/race.js` (the race's trucks, world, announcer
//! and Summit Rumble cues, fed each frame from the simulation's snapshots, the camera as the ear).
//!
//! Not yet heard, each waiting for the part of the race that gives it: crash damage's damaged knocks (no crash damage
//! yet), Community Patch 4 lakes' and meshes' water and cover (the track's water level and its ground boxes are used),
//! the cover map's roof over the cockpit for the rain, and the trucks' own lamp state for the announcer (the weather's
//! headlights stand in).

use crate::sim_thread::SimFrame;
use omc_assets::pod_set::PodSet;
use omc_assets::track::TrackBuild;
use omc_audio::commentary::{CommentaryDriver, CommentaryLine, RaceCommentary, RaceCommentaryOptions};
use omc_audio::engine::{Audio, Listener};
use omc_audio::extension::ExtensionAudio;
use omc_audio::jukebox::{Jukebox, JukeboxItem, PieceKind};
use omc_audio::mixer::{Mixer, PlayOptions, SampleSource, SoundFile, VoiceId, TAG_RACE};
use omc_audio::settings::SoundSettings;
use omc_audio::truck::{TruckAudio, TruckAudioOptions, TruckEvent, TruckFrame};
use omc_audio::world::{Emitter, HitInfo, WorldAudio, WorldAudioOptions};
use omc_render::{CameraInput, TruckPose};
use omc_rules::commentary_events::{WatchDrag, WatchFrame, WatchRace, WatchRaceTruck, WatchSound, WatchTire, WatchTruck, WatcherOptions};
use omc_rules::ground_boxes::CoverTest;
use omc_rules::sound_model::{cover_for, echo_taps, sound_range, EchoTap, EngineSounds, ObjectHit, TireSound, TruckSound};
use omc_rules::summit_sounds::SummitSounds;
use omc_sim::session::Sound;
use openphotex::mtm::sound::MtmAmbientSounds;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

/// A truck's last knocks and the tick each came in (`Sound::impact`, `crash`, `hit` are reset on each reading, and a
/// frame may skip a tick of the triple buffer).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Knocks {
    pub impact: (u64, f64),
    // Keep the last four simulation updates so a fading tail cannot
    // replace an unread peak between two displayed frames.
    recent: [(u64, [f64; 2], f64, f64); 4],
    pub wall_work: Option<f64>,
    pub crash: (u64, f64),
    pub hit: Option<(u64, omc_sim::session::ObjectHit)>,
}

/// The sim thread's side: this tick's knocks over the last ones (`seq` the tick).
pub fn mark_knocks<'a>(knocks: &mut Vec<Knocks>, seq: u64, sounds: impl Iterator<Item = &'a Sound>) {
    for (i, s) in sounds.enumerate() {
        if knocks.len() <= i {
            knocks.push(Knocks::default());
        }
        let k = &mut knocks[i];
        if let Some(work) = s.wall_work {
            k.recent[seq as usize % 4] = (seq, s.suspension_cue, work, s.crash);
        }
        if s.impact > 0.0 && s.wall_work.is_none_or(|w| w > 2.) {
            k.impact = (seq, s.impact);
            k.wall_work = s.wall_work;
        }
        if s.crash > 0.0 {
            k.crash = (seq, s.crash);
        }
        if let Some(h) = s.hit {
            k.hit = Some((seq, h));
        }
    }
}

/// The mounted install as the mixer reads it (the asset worker's `sound` and `mod`).
pub struct PodSounds(pub PodSet, pub omc_rules::settings::SoundPreference);

impl SampleSource for PodSounds {
    fn sound(&self, name: &str, only_wav: bool) -> Option<SoundFile> {
        if name.starts_with("EXT:") {
            let bytes = omc_assets::extension_store::extension_sound(&self.0, name)?;
            return Some(SoundFile { bytes, format: "wav", source_rate: None, klp: None });
        }
        let (found, klp) = omc_assets::sounds::sound_with_preference(&self.0, name, only_wav, self.1)?;
        Some(SoundFile { bytes: found.bytes, format: found.format, source_rate: found.source_rate, klp })
    }
    fn module(&self, name: &str) -> Option<Vec<u8>> {
        omc_assets::sounds::module_bytes(&self.0, name)
    }
}

/// What a race's sound needs of its build, made as the race loads.
#[derive(Default)]
pub struct RaceSound {
    pub evo_bank: bool,
    pub vfs: Option<PodSet>,
    pub ambient: Option<MtmAmbientSounds>,
    pub music: Option<String>,
    pub objects: Vec<Emitter>,
    pub hit_info: HashMap<i64, HitInfo>,
    pub hit_models: HashMap<i64, String>,
    pub hit_types: HashMap<i64, i32>,
    pub weather: i32,
    pub sit: String,
    pub drivers: Vec<CommentaryDriver>,
    /// Each entrant's truck's own engine sounds (`.TR2`), none for the game's.
    pub engine_sounds: Vec<Option<EngineSounds>>,
    /// The imported mutators' sounds, loaded before they are first asked for.
    pub extension_sounds: Vec<String>,
    pub checkpoints: usize,
    pub water_level: Option<f64>,
    pub cover: Option<CoverTest>,
    pub world_ft: f64,
    /// The install's folder, for its videos.
    pub install: Option<PathBuf>,
}

/// The race's sound set up from its build (race.js before the race starts): the ambience, the music, the objects, what
/// each box sounds like when hit, the entrants' name clips.
pub fn prepare(vfs: &PodSet, build: &TrackBuild, sit: &str, weather: i32, entrants: &[(String, String)], world_ft: f64) -> RaceSound {
    let mut hit_info = HashMap::new();
    let mut hit_models = HashMap::new();
    let mut hit_types = HashMap::new();
    for b in &build.sim.boxes {
        let i = b.sit_index as i64;
        hit_info.insert(i, HitInfo { hit_sound: b.hit_sound.clone(), kind: b.box_type as i32 });
        if !b.model_name.is_empty() {
            hit_models.insert(i, b.model_name.clone());
        }
        hit_types.insert(i, b.box_type as i32);
    }
    let objects = build
        .sounds
        .objects
        .iter()
        .map(|o| Emitter { sit_index: o.sit_index, position_ft: o.position_ft, sound: o.sound.clone(), moving: o.moving, train: o.train, fall: o.fall })
        .collect();
    // Each truck's name clips: its manifest's "Wave File" names (the catalogue's `waves`), a .TR2 without any its .TRK
    // twin's.
    let manifests = vfs.list(&[".TRK", ".TR2"]);
    let waves_in = |file: &str| -> Vec<String> {
        let key = openphotex::pod::pod_path_title(file).to_ascii_uppercase();
        let Some(hit) = manifests.iter().find(|h| openphotex::pod::pod_path_title(&h.path).eq_ignore_ascii_case(&key)) else { return Vec::new() };
        let Ok(bytes) = hit.mount.source.read(hit.entry) else { return Vec::new() };
        match openphotex::truck::manifest::parse_truck_manifest(&bytes, Some(&key)) {
            Ok(openphotex::truck::manifest::TruckManifest::Mtm(m)) => m.wave_files.clone(),
            _ => Vec::new(),
        }
    };
    let waves_of = |file: &str| {
        let twin = omc_rules::truck_files::trk_twin(file);
        let own = waves_in(file);
        if own.is_empty() && twin != file { waves_in(&twin) } else { own }
    };
    let drivers = entrants
        .iter()
        .map(|(file, name)| {
            let truck = build.render.trucks.iter().find(|t| t.file.eq_ignore_ascii_case(file)).map(|t| t.name.clone()).unwrap_or_default();
            CommentaryDriver { name: name.clone(), truck, waves: waves_of(file) }
        })
        .collect();
    let engine_sounds = entrants.iter().map(|(file, _)| build.render.trucks.iter().find(|t| t.file.eq_ignore_ascii_case(file)).and_then(|t| t.engine_sounds.clone())).collect();
    let (ra0, ra1) = (build.sim.ra0.as_deref(), build.sim.ra1.as_deref());
    RaceSound {
        evo_bank: build.render.game.starts_with("EVO"),
        vfs: Some(vfs.clone()),
        ambient: omc_assets::sounds::ambience(vfs, build.sounds.ambient.unwrap_or(0)),
        music: build.render.music_name.clone(),
        objects,
        hit_info,
        hit_models,
        hit_types,
        weather,
        sit: openphotex::pod::pod_path_title(sit),
        drivers,
        engine_sounds,
        extension_sounds: Vec::new(),
        checkpoints: build.sim.checkpoints.len(),
        water_level: build.sim.water_level_ft,
        cover: CoverTest::new(ra0, ra1, build.sim.ground_box_v6, build.sim.world_cells.max(1)),
        world_ft,
        install: None,
    }
}

/// The app's sound: the one mixer of the menus and the races (`context.menuAudio`), the jukebox, and the race's sound
/// while one runs.
pub struct GameSound {
    pub audio: Audio,
    pub settings: SoundSettings,
    source_pods: Option<PodSet>,
    pub jukebox: Option<Jukebox>,
    race: Option<RaceAudio>,
    jukebox_file: Option<PathBuf>,
    /// The jukebox dialog's rows (`crate::menu_sound`), set by the menus.
    pub jukebox_rows: Vec<omc_ui::panels::jukebox::JukeboxRow>,
}

impl GameSound {
    /// The mixer on the output device; `quiet` (the hidden test runs) puts it on kira's mock backend, so nothing is
    /// heard. The jukebox plays on where it was left when it was on (`resumeIfOn`).
    pub fn new(vfs: Option<PodSet>, settings: SoundSettings, quiet: bool) -> GameSound {
        let source: Box<dyn SampleSource> = match vfs.clone() {
            Some(v) => Box::new(PodSounds(v, settings.file_preference)),
            None => Box::new(omc_audio::mixer::NoSamples),
        };
        let mut audio = if quiet { Audio::mock(source, settings.volumes) } else { Audio::new(source, settings.volumes) };
        let jukebox_file = (!quiet).then(|| crate::storage::config_dir().join("jukebox.json"));
        let state = jukebox_file.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| omc_rules::jukebox::load_jukebox(&t)).unwrap_or_default();
        // Made whenever the install is there: the jukebox dialog lists and starts it (ui/jukebox-dialog.js).
        let jukebox = vfs.as_ref().map(|v| {
            let mut j = Jukebox::new(state, jukebox_items(v));
            j.resume_if_on(&mut audio);
            j
        });
        GameSound { audio, settings, source_pods: vfs, jukebox, race: None, jukebox_file, jukebox_rows: Vec::new() }
    }

    /// The mounted archives changed; keep the current sound preference.
    pub fn reload_source(&mut self, vfs: PodSet) {
        self.audio.set_source(Box::new(PodSounds(vfs.clone(), self.settings.file_preference)));
        self.source_pods = Some(vfs);
    }

    /// Use the saved preference in the menus and on entering the next race.
    /// Existing active races keep their selected source for the current race.
    pub fn apply_settings(&mut self, settings: SoundSettings) {
        if self.settings.file_preference != settings.file_preference {
            if let Some(v) = self.source_pods.clone() {
                self.audio.set_source(Box::new(PodSounds(v, settings.file_preference)));
            }
        }
        self.settings = settings;
        self.audio.set_volumes(settings.volumes);
    }

    /// Whether the jukebox plays in place of the game's music.
    pub fn jukebox_on(&self) -> bool {
        self.jukebox.as_ref().is_some_and(|j| j.on())
    }

    /// The race's sound starts (race.js: the menus' music stops, the race's own view of the mixer).
    pub fn start_race(&mut self, sound: RaceSound, player: usize) {
        self.audio.set_effects_paused(false);
        self.audio.set_range(sound_range(sound.weather));
        let music_off = self.jukebox_on();
        self.race = Some(RaceAudio::new(&mut self.audio, sound, &self.settings, player, music_off));
    }

    /// The race's sound ends: everything it started stops.
    pub fn end_race(&mut self) {
        if let Some(mut r) = self.race.take() {
            r.dispose(&mut self.audio);
        }
        self.audio.stop_tag(TAG_RACE);
        self.audio.set_effects_paused(false);
        self.audio.set_underwater(false);
    }

    /// Paused: the effects and the voice are silent, the music plays on.
    pub fn set_paused(&mut self, on: bool) {
        self.audio.set_effects_paused(on);
    }

    /// The player's horn and YeeHaw keys.
    pub fn horn(&mut self, pos: [f64; 3]) {
        self.horn_of(0, pos);
    }
    pub fn yeehaw(&mut self, pos: [f64; 3]) {
        self.yeehaw_of(0, pos);
    }
    /// Another truck's horn (a network race's, race.js `truckAudio.horn(fx.truck, pos)`).
    pub fn horn_of(&mut self, truck: usize, pos: [f64; 3]) {
        if let Some(r) = self.race.as_mut() {
            r.trucks.horn(&mut self.audio, truck, pos);
        }
    }
    pub fn yeehaw_of(&mut self, truck: usize, pos: [f64; 3]) {
        if let Some(r) = self.race.as_mut() {
            r.trucks.yeehaw(&mut self.audio, truck, pos);
        }
    }

    /// A top-crush car crushed, heard from where it is: in a film dry, as its trucks are; in the race with its echoes and
    /// lower from under water, as an object struck is (`TruckEvent::Hit`).
    pub fn crunch(&mut self, c: &omc_rules::crush_effects::Crunch, film: bool) {
        let name = omc_rules::crush_effects::CRUNCH_SOUND;
        if film {
            self.audio.play(name, &PlayOptions::gain(c.gain).rate(c.rate).at(Some(c.pos)).tag(omc_audio::mixer::TAG_REPLAY));
        } else if let Some(r) = self.race.as_ref() {
            let (under, echo) = (r.source_under(c.pos), r.echo_of(c.pos));
            let mix = omc_rules::sound_model::underwater_mix(under, r.listener_under);
            self.audio.play(name, &PlayOptions::gain(c.gain * mix.gain).rate(c.rate * mix.rate).at(Some(c.pos)).echo(&echo).tag(TAG_RACE));
        }
    }

    /// The race's instant replay plays over it: the race's trucks are hushed until it closes.
    pub fn mute_race_trucks(&mut self, on: bool) {
        if let Some(r) = self.race.as_mut() {
            r.trucks.set_muted(&mut self.audio, on);
            r.extensions.set_muted(&mut self.audio, on);
        }
    }

    /// The race's level's checkpoint and lap sounds (its SOUNDnnn.TXT's), for a replay's cues.
    pub fn race_cues(&self) -> (Option<String>, Option<String>) {
        self.race.as_ref().and_then(|r| r.cues.clone()).map(|(a, b)| (Some(a), Some(b))).unwrap_or((None, None))
    }

    /// One frame of the race (race.js `loop`'s sound): returns the announcer's line to show, if any.
    pub fn race_frame(&mut self, f: &RaceFrame) -> Option<CommentaryLine> {
        if let Some(on) = self.jukebox_tick() {
            if let Some(r) = self.race.as_mut() {
                r.world.refresh_music(&mut self.audio, on);
            }
        }
        let r = self.race.as_mut()?;
        r.trucks.set_own_sounds(&mut self.audio, self.settings.truck_engine_sounds);
        r.frame(&mut self.audio, f)
    }

    /// The jukebox's frame, in the menus and in races: the next piece when one ends, its state stored when it changed
    /// (game/jukebox.js). Some(on) when it started or stopped playing in place of the game's music (`onActive`).
    pub fn jukebox_tick(&mut self) -> Option<bool> {
        let j = self.jukebox.as_mut()?;
        j.update(&mut self.audio);
        let active = j.take_active();
        if j.take_changed() {
            if let Some(p) = &self.jukebox_file {
                let _ = std::fs::create_dir_all(p.parent().unwrap_or(p));
                let _ = std::fs::write(p, j.save_text());
            }
        }
        active
    }
}

impl Drop for GameSound {
    fn drop(&mut self) {
        self.end_race();
    }
}

/// The app's side of the sound (one field of `App`): the mixer (the menus' one, handed over by `menu_sound`, or made
/// for a race launched directly), the race's sound, and the result video when the results come.
#[derive(Default)]
pub struct AppAudio {
    pub sound: Option<GameSound>,
    replay: Option<crate::replay::ReplayAudio>,
    videos: Option<crate::video::VideoRun>,
    install: Option<PathBuf>,
    results_seen: bool,
    paused_sim: bool,
    /// The audio trace's race seconds and next print (`OMC_AUDIO_TRACE`).
    trace: Option<(f64, f64)>,
}

impl AppAudio {
    /// A race starts: the mixer made the first time (on kira's mock backend in the hidden runs: nothing heard), the
    /// race's sound started. The start videos are the launch's (`crate::menu_sound`, as OpenMTM2's `main.js` plays
    /// them before the first screen), not a race's: `_intro` and `_sim` are no longer used for them.
    pub fn attach(&mut self, race: RaceSound, settings: &omc_rules::settings::Settings, quiet: bool, _intro: bool, _sim: &crate::sim_thread::SimHandle) {
        let s = SoundSettings::from(settings);
        let vfs = race.vfs.clone();
        let sound = self.sound.get_or_insert_with(|| GameSound::new(vfs, s, quiet));
        sound.apply_settings(s);
        if race.install.is_some() {
            self.install.clone_from(&race.install);
        }
        sound.start_race(race, 0);
        self.results_seen = false;
        self.trace = (quiet && std::env::var_os("OMC_AUDIO_TRACE").is_some()).then_some((0.0, 0.0));
    }

    /// Options' sound levels put to use as they change, during the race too (the menus' `menu_sound::frame` does the
    /// same): the master, effects and music volumes and the mute (OpenMTM2's options panel calls `setVolumes` live).
    pub fn set_volumes(&mut self, settings: &omc_rules::settings::Settings) {
        let Some(sound) = self.sound.as_mut() else { return };
        let mut now = SoundSettings::from(settings);
        now.file_preference = sound.settings.file_preference;
        if sound.settings != now {
            sound.apply_settings(now);
        }
    }

    /// Whether a video is up (the race waits behind it).
    pub fn video_playing(&self) -> bool {
        self.videos.is_some()
    }

    /// A key or a click while a video plays: true when the video took it.
    pub fn key(&mut self, escape: bool) -> bool {
        match self.videos.as_mut() {
            Some(v) => {
                v.key(escape);
                true
            }
            None => false,
        }
    }

    /// The video's frame in place of the race's; true when it drew one.
    pub fn video_frame(&mut self, renderer: &mut omc_render::Renderer, pad_down: bool, sim: &crate::sim_thread::SimHandle) -> bool {
        let (Some(v), Some(sound)) = (self.videos.as_mut(), self.sound.as_mut()) else { return false };
        v.pad(pad_down);
        if v.frame(renderer, &mut sound.audio, pad_down) {
            return true;
        }
        self.videos = None;
        if std::mem::take(&mut self.paused_sim) {
            sim.send(crate::sim_thread::SimCommand::Pause(false));
        }
        false
    }

    /// The results came: the game's video for the player's place (Win, Lose or Other, the WCW ones after a Summit
    /// Rumble), once, when the settings play them.
    pub fn results(&mut self, results: Option<&omc_sim::session::RaceView>, settings: &omc_rules::settings::Settings, quiet: bool) {
        let Some(r) = results else { return };
        if std::mem::replace(&mut self.results_seen, true) || !settings.result_videos || quiet {
            return;
        }
        let (Some(folder), Some(me)) = (&self.install, r.trucks.first()) else { return };
        if me.place == 0 {
            return;
        }
        let random = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as f64 / 1e9).unwrap_or(0.0);
        if let Some(path) = crate::video::InstallVideos::read(folder).result(me.place as usize, r.trucks.len(), r.summit.is_some(), random) {
            self.videos = Some(crate::video::VideoRun::new(vec![path]));
        }
    }

    pub fn frame(&mut self, f: &RaceFrame) -> Option<CommentaryLine> {
        let s = self.sound.as_mut()?;
        // The hidden runs' audio trace (`OMC_AUDIO_TRACE=1`, docs/RENDER_HOOKS.md): the mock backend plays in step with
        // the race, and the live voices are printed every 5 s.
        if let Some(t) = self.trace.as_mut() {
            s.audio.pump_mock(f.dt);
            t.0 += f.dt;
            if t.0 >= t.1 {
                t.1 += 5.0;
                eprintln!("audio trace {:.0} s: {}", t.0, s.audio.trace());
            }
        }
        s.race_frame(f)
    }

    pub fn set_paused(&mut self, on: bool) {
        if let Some(s) = self.sound.as_mut() {
            s.set_paused(on);
        }
    }

    /// Lightning flashed (weather-scene.js `onLightning`): the thunder follows.
    pub fn thunder(&mut self) {
        if let Some(r) = self.sound.as_mut().and_then(|s| s.race.as_mut()) {
            r.world.thunder();
        }
    }

    /// A top-crush car crushed (OpenMTM2 world-audio.js `crunch`), in the race or in a replay's `film`.
    pub fn crunch(&mut self, c: &omc_rules::crush_effects::Crunch, film: bool) {
        let Some(s) = self.sound.as_mut() else { return };
        s.crunch(c, film);
    }

    pub fn horn(&mut self, pos: [f64; 3]) {
        if let Some(s) = self.sound.as_mut() {
            s.horn(pos);
        }
    }

    pub fn yeehaw(&mut self, pos: [f64; 3]) {
        if let Some(s) = self.sound.as_mut() {
            s.yeehaw(pos);
        }
    }

    /// Another truck's horn or YeeHaw (a network race's).
    pub fn horn_of(&mut self, truck: usize, pos: [f64; 3]) {
        if let Some(s) = self.sound.as_mut() {
            s.horn_of(truck, pos);
        }
    }
    pub fn yeehaw_of(&mut self, truck: usize, pos: [f64; 3]) {
        if let Some(s) = self.sound.as_mut() {
            s.yeehaw_of(truck, pos);
        }
    }

    /// A replay opens: its own trucks' sound, the race's hushed (`in_race`) until it closes.
    pub fn open_replay(&mut self, count: usize, in_race: bool) {
        let Some(s) = self.sound.as_mut() else { return };
        if in_race {
            s.mute_race_trucks(true);
        }
        let (c, l) = s.race_cues();
        self.replay = Some(crate::replay::ReplayAudio::new(count, &s.settings, (c.as_deref(), l.as_deref()), s.race.as_ref().map(|r| r.engine_sounds.clone()).unwrap_or_default()));
    }

    /// A frame of film heard.
    pub fn hear_replay(&mut self, film: &crate::replay::FilmFrame) {
        if let (Some(r), Some(s)) = (self.replay.as_mut(), self.sound.as_mut()) {
            let own = s.settings.truck_engine_sounds;
            r.hear(&mut s.audio, film, own);
        }
        for c in &film.crunches {
            self.crunch(c, true);
        }
        if film.thunder {
            self.thunder();
        }
    }

    /// The replay closed: its voices stop, the race's trucks are heard again.
    pub fn close_replay(&mut self, in_race: bool) {
        if let (Some(mut r), Some(s)) = (self.replay.take(), self.sound.as_mut()) {
            r.close(&mut s.audio, in_race);
            s.mute_race_trucks(false);
        }
    }

    /// The race is over and left: its sound stops (the mixer stays for the menus).
    pub fn end(&mut self) {
        self.close_replay(false);
        if let Some(s) = self.sound.as_mut() {
            s.end_race();
        }
        self.videos = None;
    }
}

/// The jukebox's list from the mounted archives (worker/jukebox-list.js over the catalogue's tracks).
pub fn jukebox_items(vfs: &PodSet) -> Vec<JukeboxItem> {
    let catalog = omc_assets::catalog::build_catalog(vfs);
    let tracks: Vec<omc_assets::jukebox_list::JukeboxTrack> = catalog
        .tracks
        .iter()
        .map(|t| omc_assets::jukebox_list::JukeboxTrack {
            path: t.path.clone(),
            name: t.name.clone(),
            game: Some(t.game.clone()),
            scope: t.scope.clone(),
            level: (!t.level.is_empty()).then(|| t.level.clone()),
        })
        .collect();
    omc_assets::jukebox_list::build_jukebox_list(vfs, &tracks)
        .into_iter()
        .map(|e| JukeboxItem { kind: if e.kind == omc_assets::jukebox_list::JukeboxKind::Mod { PieceKind::Mod } else { PieceKind::Sound }, id: e.id, stem: e.stem })
        .collect()
}

/// What the race's frame gives its sound.
pub struct RaceFrame<'a> {
    pub sim: &'a SimFrame,
    /// The trucks as drawn this frame (their places are what is heard).
    pub shown: &'a [TruckPose],
    pub camera: &'a CameraInput,
    pub dt: f64,
    /// The view (0 the cockpit, 3 the BlimpCam) and the truck it watches.
    pub view: u32,
    pub target: usize,
    pub paused: bool,
    /// The race is over and the results are being made.
    pub finishing: bool,
    /// MTM2's blimp's place (game feet, its own world), where the race has one: its engine's hum comes from there.
    pub blimp: Option<[f64; 3]>,
}

/// The race's own sound (race.js between `createWorldAudio` and the cleanups).
struct RaceAudio {
    trucks: TruckAudio,
    /// What the imported mutators sound, and the last tick of theirs taken.
    extensions: ExtensionAudio,
    effects_seen: u64,
    /// The trucks' own engine sounds, for a replay of the race.
    engine_sounds: Vec<Option<EngineSounds>>,
    world: WorldAudio,
    commentary: Option<RaceCommentary>,
    commentary_setup: Option<RaceCommentaryOptions>,
    summit: SummitSounds,
    summit_voice: Option<VoiceId>,
    /// The blimp's hum (race.js `blimpHum`).
    blimp_voice: Option<VoiceId>,
    seen: Vec<Knocks>,
    last_laps: Option<u32>,
    last_checkpoint: Option<usize>,
    water_level: Option<f64>,
    cover: Option<CoverTest>,
    weather: i32,
    world_ft: f64,
    checkpoints: usize,
    listener_under: bool,
    cues: Option<(String, String)>,
    clock: Instant,
}

/// Whether the eye is under the water (game/water.js `isUnderwater`): below the level, never in Snow.
fn under_water(y: f64, level: Option<f64>, weather: i32) -> bool {
    omc_rules::weather::plain_weather(weather) != 5 && level.is_some_and(|l| y < l)
}

impl RaceAudio {
    fn new(m: &mut dyn Mixer, s: RaceSound, settings: &SoundSettings, player: usize, music_off: bool) -> RaceAudio {
        let count = s.drivers.len().max(1);
        let opts = TruckAudioOptions { kooky_horn: settings.kooky_horn, mtm1_sounds: settings.mtm1_sounds, air_calls: settings.air_calls(), tag: TAG_RACE };
        let cues = s.ambient.as_ref().map(|a| (a.checkpoint_wav.clone(), a.finish_lap_wav.clone()));
        let world = WorldAudio::new(
            m,
            WorldAudioOptions {
                evo_bank: s.evo_bank,
                ambient: s.ambient,
                cues: None,
                weather: s.weather,
                music: s.music,
                objects: s.objects,
                hit_info: s.hit_info,
                music_off,
                tag: TAG_RACE,
            },
            0x0077_0a1d,
        );
        let commentary_setup = (settings.commentary || settings.text_commentary).then(|| RaceCommentaryOptions {
            drivers: s.drivers,
            voice: settings.commentary,
            text: settings.text_commentary,
            cp3: settings.cp3_commentary,
            truck_names: settings.commentary_truck_names,
            watcher: WatcherOptions { player, sit: s.sit, hit_models: s.hit_models, hit_types: s.hit_types, ..Default::default() },
        });
        m.preload(&s.extension_sounds.iter().map(String::as_str).collect::<Vec<_>>());
        RaceAudio {
            extensions: ExtensionAudio::new(count, player, TAG_RACE),
            effects_seen: 0,
            trucks: TruckAudio::new(count, player, opts, 0x7ec0_ffee).with_engine_sounds(s.engine_sounds.clone()),
            engine_sounds: s.engine_sounds,
            world,
            commentary: None,
            commentary_setup,
            summit: SummitSounds::default(),
            summit_voice: None,
            blimp_voice: None,
            seen: Vec::new(),
            last_laps: None,
            last_checkpoint: None,
            water_level: s.water_level,
            cover: s.cover,
            weather: s.weather,
            world_ft: if s.world_ft > 0.0 { s.world_ft } else { 8192.0 },
            checkpoints: s.checkpoints,
            listener_under: false,
            cues,
            clock: Instant::now(),
        }
    }

    fn source_under(&self, pos: [f64; 3]) -> bool {
        under_water(pos[1], self.water_level, self.weather)
    }

    /// The echo under cover where a sound comes from (race.js `echoOf`).
    fn echo_of(&self, pos: [f64; 3]) -> Vec<EchoTap> {
        let boxes = self.cover.as_ref().map(|c| move |x: f64, y: f64, z: f64| c.covered(x, y, z));
        let boxes_ref: Option<&dyn Fn(f64, f64, f64) -> bool> = boxes.as_ref().map(|b| b as &dyn Fn(f64, f64, f64) -> bool);
        let covered = cover_for(pos, boxes_ref, None);
        let covered_ref: Option<&dyn Fn(f64, f64, f64) -> bool> = covered.as_ref().map(|c| c as &dyn Fn(f64, f64, f64) -> bool);
        echo_taps(Some(pos), covered_ref, self.source_under(pos), self.listener_under)
    }

    /// A truck's sound this frame from the sim's, its knocks taken once.
    fn truck_sound(&mut self, i: usize, s: &Sound, knocks: Option<&Knocks>) -> TruckSound {
        while self.seen.len() <= i {
            self.seen.push(Knocks::default());
        }
        let seen = &mut self.seen[i];
        let mut suspension_cue = [0.; 2];
        let mut work = s.wall_work.map(|_| 0.);
        let (mut impact, mut crash, mut hit) = (0.0, 0.0, None);
        if let Some(k) = knocks {
            if k.impact.0 > seen.impact.0 {
                impact = k.impact.1;
                work = k.wall_work.or(work);
            }
            if k.crash.0 > seen.crash.0 {
                crash = k.crash.1;
            }
            if let Some((seq, h)) = k.hit {
                if seen.hit.is_none_or(|(s, _)| seq > s) {
                    hit = Some(ObjectHit { sit_index: h.sit_index, force: h.force, offset: h.offset });
                }
            }
            if let Some(energy) = work.as_mut() {
                for (old, &(seq, cues, w, closing)) in seen.recent.iter().zip(k.recent.iter()) {
                    if seq <= old.0 {
                        continue;
                    }
                    for a in 0..2 {
                        suspension_cue[a] = f64::max(suspension_cue[a], cues[a]);
                    }
                    *energy = f64::max(*energy, w);
                    crash = f64::max(crash, closing);
                }
            }
            *seen = *k;
        }
        TruckSound {
            weather: s.weather,
            in_water: s.in_water,
            vy: s.vy,
            rpm: s.rpm,
            throttle: s.throttle,
            brake: s.brake,
            gear: s.gear,
            airborne: s.airborne,
            forward: s.forward,
            speed: s.speed,
            impact,
            suspension_cue,
            wall_work: work,
            crash,
            hit,
            clearance: s.clearance,
            tires: s.tires.map(|t| TireSound { on_ground: t.on_ground, grip: t.grip, force: t.force, spin: t.spin, surface: t.surface, lateral: t.lateral }),
            heli: s.heli,
            heli_teryl: s.heli_teryl,
            heli_pos: s.heli_pos,
        }
    }

    /// What the imported mutators sound (race.js `latest.effects`): the loops of the last tick, and what every tick since the
    /// last frame plays once.
    fn extension_sounds(&mut self, m: &mut Audio, f: &RaceFrame, listener: [f64; 3]) {
        let new = &f.sim.effects[f.sim.effects.partition_point(|e| e.0 <= self.effects_seen)..];
        let place = |i: usize| f.shown.get(i).map(|p| p.pos).unwrap_or_default();
        if let Some((seq, last)) = new.last() {
            self.effects_seen = *seq;
            self.trucks.engines = last.iter().map(|e| e.as_ref().map_or(1.0, |e| e.engine)).collect();
            for i in 0..last.len() {
                let loops = last[i].iter().flat_map(|e| &e.loops).map(|s| (&*s.name, s.volume, s.rate));
                let shots = new.iter().filter_map(|(_, t)| t.get(i)?.as_ref()).flat_map(|e| &e.shots).map(|s| (&*s.name, s.volume, s.rate));
                self.extensions.take(m, i, loops, shots, place(i), listener);
            }
        }
        for i in 0..f.shown.len() {
            self.extensions.follow(m, i, place(i));
        }
    }

    fn frame(&mut self, m: &mut Audio, f: &RaceFrame) -> Option<CommentaryLine> {
        let cam = f.camera;
        let listener = cam.position;
        // The sound under water: the master level drops, and the trucks and the world are heard muffled.
        let under = under_water(listener[1], self.water_level, self.weather);
        self.listener_under = under;
        m.set_underwater(under);
        let race = f.sim.race.as_ref();
        let clock = race.map(|r| if r.started { 3.0 + r.clock } else { 3.0 - r.countdown });
        let sounds: Vec<TruckSound> = f.sim.sounds.iter().enumerate().map(|(i, s)| self.truck_sound(i, s, f.sim.knocks.get(i))).collect();
        if !f.finishing {
            self.extension_sounds(m, f, listener);
            let frames: Vec<TruckFrame> = sounds
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let pos = f.shown.get(i).map(|p| p.pos).unwrap_or_default();
                    TruckFrame { pos, sound: Some(*s), damaged: false, echo: self.echo_of(pos) }
                })
                .collect();
            let events = self.trucks.update(m, f.dt, &frames, listener, clock, under);
            for e in events {
                match e {
                    // An object struck under water sounds lower; Snow's water is ice.
                    TruckEvent::Hit { sit_index, force, pos, truck } => {
                        let (su, echo) = (self.source_under(pos), self.echo_of(pos));
                        if sounds[truck].wall_work.is_some() {
                            let level = (force / 18.).clamp(0., 1.).powf(1.35);
                            let boost = if self.world.rigid_hit(sit_index) { 1. + 0.9 * ((force - 8.) / 40.).clamp(0., 1.) } else { 1. };
                            self.world.hit_scaled(m, sit_index, force, pos, su, &echo, level * boost);
                        } else {
                            self.world.hit(m, sit_index, force, pos, su, &echo);
                        }
                    }
                    TruckEvent::Crash { pos, own, evo, .. } => {
                        let (su, echo) = (self.source_under(pos), self.echo_of(pos));
                        self.world.crash_bank(m, if own { None } else { Some(pos) }, su, &echo, evo);
                    }
                }
            }
        }
        // The level's own sounds are placed in the simulation's world.
        let w = self.world_ft;
        let heard = [listener[0].rem_euclid(w), listener[1], listener[2].rem_euclid(w)];
        self.world.set_listener(under, f.view == 0, false);
        if !f.finishing {
            let moved: HashMap<i64, [f64; 3]> = f.sim.moved.iter().map(|o| (o.sit_index, o.pos)).collect();
            self.world.update(m, f.dt, heard, &moved);
        }
        // The blimp's engine (race.js: blimp2.wav looped, gain 1.4, rate 1.5, from where it flies), heard from the copy
        // of it nearest the listener, the one drawn.
        match f.blimp {
            Some(p) => {
                let at = omc_render::frame::nearest_copy(p, listener, w);
                match self.blimp_voice {
                    Some(v) => m.set_position(v, at),
                    None => self.blimp_voice = m.play("BLIMP2", &PlayOptions::looped(1.4).rate(1.5).at(Some(at)).tag(TAG_RACE)),
                }
            }
            None => {
                if let Some(v) = self.blimp_voice.take() {
                    m.stop(v);
                }
            }
        }
        // The checkpoint and lap cues, and the Summit Rumble's, from the watched truck's race (race.js).
        let mut line = None;
        if let Some(r) = race {
            let watched = r.trucks.get(f.target).or(r.trucks.first());
            if let Some(me) = watched {
                if self.last_laps.is_some_and(|l| me.laps > l) {
                    self.world.lap_done(m);
                } else if self.last_checkpoint.is_some_and(|c| c != me.checkpoint) && r.summit.is_none() && r.started {
                    self.world.checkpoint(m);
                }
                self.last_laps = Some(me.laps);
                self.last_checkpoint = Some(me.checkpoint);
            }
            if r.summit.is_some() && r.started {
                if let Some(me) = r.trucks.first() {
                    let playing = self.summit_voice.is_some_and(|v| m.playing(v));
                    if let Some(p) = self.summit.update(me.score, playing) {
                        if p.stop_last {
                            if let Some(v) = self.summit_voice.take() {
                                m.stop(v);
                            }
                        }
                        let spec = p.cue.spec();
                        self.summit_voice = m.play(spec.sample, &PlayOptions::gain(spec.gain).tag(TAG_RACE));
                    }
                }
            }
            // The announcer, while the race runs.
            if let Some(o) = self.commentary_setup.take() {
                let mut o = o;
                o.watcher.summit = r.summit.is_some();
                o.watcher.drag = r.drag.is_some();
                self.commentary = Some(RaceCommentary::new(o, 0x00c0_33e7));
            }
            if !f.paused && !f.finishing {
                if let Some(c) = self.commentary.as_mut() {
                    let frame = watch_frame(self.clock.elapsed().as_secs_f64(), f, &sounds, self.weather, self.checkpoints);
                    line = c.frame(m, &frame, f.dt);
                }
            }
        }
        m.set_listener(Listener { position: listener, forward: cam.forward, up: cam.up });
        line
    }

    fn dispose(&mut self, m: &mut dyn Mixer) {
        if let Some(c) = self.commentary.as_mut() {
            c.dispose(m);
        }
        self.world.dispose(m);
        self.extensions.dispose(m);
        self.trucks.dispose(m);
    }
}

/// The announcer's view of the frame (race.js `watcher.update`'s argument).
fn watch_frame(now: f64, f: &RaceFrame, sounds: &[TruckSound], weather: i32, checkpoints: usize) -> WatchFrame {
    let lit = if omc_rules::weather::weather_look(weather).headlights { 2 } else { 0 };
    let race = f.sim.race.as_ref().map(|r| WatchRace {
        started: r.started,
        laps: r.laps as i32,
        trucks: r
            .trucks
            .iter()
            .map(|t| {
                Some(WatchRaceTruck {
                    place: (t.place > 0).then_some(t.place as i32),
                    finished: t.finished,
                    missed: t.missed,
                    checkpoint: t.checkpoint as i32,
                    laps: t.laps as i32,
                    score: t.score,
                    dq: t.dq.map(|d| d.name().to_string()),
                    dq_line: t.dq_line.map(|l| if l == omc_sim::drag_race::Line::Edge { "edge".to_string() } else { "centre".to_string() }),
                    reaction: t.reaction,
                })
            })
            .collect(),
        summit_states: r.summit.as_ref().map(|(_, s)| s.iter().map(|v| *v as i32).collect()),
        drag: r.drag.as_ref().map(|d| WatchDrag {
            phase: match d.phase {
                omc_sim::drag_race::DragPhase::Prestage => "prestage",
                omc_sim::drag_race::DragPhase::Stage => "stage",
                omc_sim::drag_race::DragPhase::Tree => "tree",
                omc_sim::drag_race::DragPhase::Go => "go",
            }
            .to_string(),
            phase_time: d.phase_time,
            lamps: d.lamps.iter().map(|v| *v as i32).collect(),
        }),
    });
    let trucks = f
        .sim
        .trucks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let s = sounds.get(i)?;
            let m = t.current.matrix;
            Some(WatchTruck {
                pos: f.shown.get(i).map(|p| p.pos).unwrap_or(t.current.pos),
                up: m[4],
                forward_y: m[5],
                sound: WatchSound {
                    airborne: s.airborne,
                    clearance: s.clearance,
                    collide: f.sim.sounds.get(i).map(|s| s.collide).unwrap_or(0.0),
                    hit: s.hit.map(|h| h.sit_index),
                    heli: s.heli,
                    speed: s.speed,
                    tires: s.tires.iter().map(|t| WatchTire { on_ground: t.on_ground, surface: t.surface }).collect(),
                },
            })
        })
        .collect();
    WatchFrame {
        now,
        watched: Some(f.target),
        blimp: f.view == 3,
        weather,
        lamps: vec![lit; f.sim.trucks.len()],
        checkpoints,
        race,
        trucks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_preserves_unread_peaks_once() {
        let mut k = Vec::new();
        let mut r = RaceAudio::new(&mut omc_audio::mixer::testing::RecordingMixer::new(), RaceSound::default(), &SoundSettings::default(), 0, false);
        let mut s = Sound { wall_work: Some(90000.), impact: 5000., suspension_cue: [0.7, 0.], ..sound() };
        mark_knocks(&mut k, 3, std::iter::once(&s));
        s.wall_work = Some(80.);
        s.suspension_cue = [0.04, 0.1];
        mark_knocks(&mut k, 4, std::iter::once(&s));
        let got = r.truck_sound(0, &s, k.first());
        assert_eq!(got.wall_work, Some(90000.));
        assert_eq!(got.suspension_cue, [0.7, 0.1]);
        let again = r.truck_sound(0, &s, k.first());
        assert_eq!(again.suspension_cue, [0.; 2]);
        assert_eq!(again.wall_work, Some(0.));
    }

    #[test]
    fn knocks_are_heard_once() {
        let s = Sound { impact: 5000.0, ..sound() };
        let mut k = Vec::new();
        mark_knocks(&mut k, 3, std::iter::once(&s));
        let mut r = RaceAudio::new(&mut omc_audio::mixer::testing::RecordingMixer::new(), RaceSound::default(), &SoundSettings::default(), 0, false);
        assert_eq!(r.truck_sound(0, &s, k.first()).impact, 5000.0);
        assert_eq!(r.truck_sound(0, &s, k.first()).impact, 0.0, "the same tick's knock is not heard twice");
        mark_knocks(&mut k, 5, std::iter::once(&s));
        assert_eq!(r.truck_sound(0, &s, k.first()).impact, 5000.0);
    }

    /// The install's own sounds decode in the mixer (kira's decoders on the game's 8-bit WAVs), on the mock backend.
    #[test]
    fn the_installs_sounds_decode_and_play_silently() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let folder = std::path::PathBuf::from(home).join("games/mtm2");
        // Only with a game folder: without a POD.INI the install mounts the default list and finds nothing.
        if omc_assets::install::find_case_insensitive(&folder, "POD.INI").is_none() {
            return;
        }
        let Ok(install) = omc_assets::install::mount_install(&folder) else { return };
        let mut audio = Audio::mock(Box::new(PodSounds(install.pods.clone(), Default::default())), omc_audio::settings::Volumes::default());
        for name in ["STARTIDL", "M1-2-M2", "ACCEL3B", "SKID-D1", "HORN1", "YEEHAW", "CRASH1", "airhorn.wav", "check2.wav", "SPLASH1", "WTR-ABV1", "SPLASH"] {
            assert!(audio.has_sample(name), "{name}");
        }
        let v = audio.play("ACCEL3B", &PlayOptions { random_start: true, ..PlayOptions::looped(1.0) }).expect("a voice");
        audio.set_listener(Listener::default());
        audio.process_mock(8);
        assert!(audio.playing(v));
        audio.stop_tag(0);
    }

    /// The engine's loops and the music go on round their loops for minutes (they once stopped after one pass).
    #[test]
    fn the_installs_loops_play_on() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let folder = std::path::PathBuf::from(home).join("games/mtm2");
        // Only with a game folder: without a POD.INI the install mounts the default list and finds nothing.
        if omc_assets::install::find_case_insensitive(&folder, "POD.INI").is_none() {
            return;
        }
        let Ok(install) = omc_assets::install::mount_install(&folder) else { return };
        let mut audio = Audio::mock(Box::new(PodSounds(install.pods.clone(), Default::default())), omc_audio::settings::Volumes::default());
        let mut voices = Vec::new();
        for (name, rate) in [("STARTIDL", 1.0), ("M1-2-M2", 1.3), ("ACCEL3B", 0.8), ("FARM", 1.0)] {
            let o = PlayOptions { random_start: true, ..PlayOptions::looped(0.5) }.rate(rate).at(Some([30.0, 0.0, 0.0]));
            voices.push((name, audio.play(name, &o).expect(name)));
        }
        for step in 0..(150 * 60) {
            audio.set_listener(Listener::default());
            audio.pump_mock(1.0 / 60.0);
            for (name, v) in &voices {
                assert!(audio.playing(*v), "{name} stopped after {:.1} s: {}", step as f64 / 60.0, audio.trace());
            }
        }
    }

    #[test]
    fn under_water_but_never_in_snow() {
        assert!(under_water(1.0, Some(2.0), 0));
        assert!(!under_water(1.0, Some(2.0), 5));
        assert!(!under_water(3.0, Some(2.0), 0));
        assert!(!under_water(1.0, None, 0));
    }

    fn sound() -> Sound {
        let tire = omc_sim::session::TireSound { on_ground: true, grip: 1000.0, force: [0.0; 3], spin: 0.0, surface: 200, lateral: 0.0, slip: 0.0, v_lat: 0.0, rolls: 2.75 };
        Sound {
            weather: 0,
            in_water: false,
            vy: 0.0,
            rpm: 2000.0,
            throttle: 0.0,
            brake: 0.0,
            gear: 4,
            airborne: 0,
            forward: 0.0,
            speed: 0.0,
            vx: 0.0,
            bottoming: 0.0,
            collide: 0.0,
            crash: 0.0,
            impact: 0.0,
            suspension_cue: [0.; 2],
            wall_work: None,
            hit: None,
            clearance: 0.0,
            splash: false,
            tires: [tire; 4],
            surface: 2,
            heli: false,
            heli_teryl: false,
            heli_pos: None,
        }
    }
}
