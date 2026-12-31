//! The world's sound in a race, ported from OpenMTM2 `src/audio/world-audio.js`: the level's ambience (`DATA\SOUNDnnn.TXT`:
//! one-shots that fire at random intervals while the weather's bit is set in their mask, and loops), the rain, thunder
//! after lightning, the level's music, the checkpoint and lap sounds, the objects that sound by themselves (a train, a
//! crossing bell, a crowd), an object's sound when it is hit, and two trucks' crash. Ambient one-shots are heard from a
//! random spot around the listener, as the file gives no positions.
//!
//! Community Patch 4's waterfalls (their loops from the copy of the world nearest the listener) come with the falls
//! themselves in Phase 5.

use crate::mixer::{Bus, Mixer, PlayOptions, Tag, VoiceId};
use omc_rules::sound_model::{next_delay, object_hit_sound, rain_jitter, rain_on_roof, roof_gain, truck_crash_sound, underwater_mix, EchoTap, RAIN_UNDERWATER_PITCH, UNDERWATER_PITCH};
use omc_rules::world_sounds::{checkpoint_sounds, cue_gain, is_bell, AMBIENT_LOOPS_MAX, AMBIENT_SHOTS_MAX, HIT_MIN_SPEED, MOD_MUSIC_GAIN, RAIN_LOOP_GAIN, STOCK_CHECKPOINT, STOCK_LAP, THUNDER};
use openphotex::mtm::sound::{weather_mask_includes, MtmAmbientSounds, MtmOneShotSound};
use std::collections::HashMap;

/// An object with a sound of its own (track-build.js `soundObjects`).
#[derive(Debug, Clone, PartialEq)]
pub struct Emitter {
    pub sit_index: i64,
    pub position_ft: [f64; 3],
    pub sound: String,
    pub moving: bool,
    /// A train (box type 10); a Community Patch 3 mover (type 13) has neither bells nor horns.
    pub train: bool,
    /// A Community Patch 4 waterfall's loop: its volume and hearing, heard within the engine's 1000 ft (world-audio.js).
    pub fall: Option<(f64, f64)>,
}

/// What an object makes when it is hit: the SIT's own sound for it and its box type.
#[derive(Debug, Clone, PartialEq)]
pub struct HitInfo {
    pub hit_sound: Option<String>,
    pub kind: i32,
}

/// What the world's sound starts from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WorldAudioOptions {
    pub ambient: Option<MtmAmbientSounds>,
    /// The level script's checkpoint and lap sounds (`cues`, which a replay passes without the ambience); None: the
    /// ambient script's.
    pub cues: Option<(String, String)>,
    pub weather: i32,
    pub music: Option<String>,
    pub objects: Vec<Emitter>,
    pub hit_info: HashMap<i64, HitInfo>,
    /// The jukebox plays in the music's place.
    pub music_off: bool,
    pub tag: Tag,
}

/// What the world's sound tells the race (world-audio.js `onEvent`): for the announcer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldEvent {
    Train,
    Cow,
}

struct Live {
    e: Emitter,
    pos: [f64; 3],
    voice: Option<VoiceId>,
}

/// The world's sound (`createWorldAudio`).
pub struct WorldAudio {
    ambient: Option<MtmAmbientSounds>,
    checkpoint: String,
    lap: String,
    weather: i32,
    music: Option<String>,
    loops: Vec<VoiceId>,
    ambient_shot: Option<MtmOneShotSound>,
    ambient_left: f64,
    ambient_voice: Option<VoiceId>,
    last_ambient: Option<String>,
    music_voice: Option<VoiceId>,
    rain_voice: Option<VoiceId>,
    roof_voice: Option<VoiceId>,
    underwater: bool,
    cockpit: bool,
    covered: bool,
    pending: Vec<f64>,
    emitters: Vec<Live>,
    hit_info: HashMap<i64, HitInfo>,
    sounding: HashMap<i64, VoiceId>,
    train_horn_at: f64,
    clock: f64,
    tag: Tag,
    rng: crate::truck::Xorshift,
    events: Vec<WorldEvent>,
}

fn stop(m: &mut dyn Mixer, v: &mut Option<VoiceId>) {
    if let Some(id) = v.take() {
        m.stop(id);
    }
}

fn near(a: [f64; 3], b: [f64; 3], range: f64) -> bool {
    (a[0] - b[0]).hypot(a[2] - b[2]) < range
}

impl WorldAudio {
    pub fn new(m: &mut dyn Mixer, o: WorldAudioOptions, seed: u64) -> WorldAudio {
        // The checkpoint and lap sounds: the level's script's, or the stock ones when it has none or names a WAV the
        // install lacks.
        let script = o.cues.clone().or_else(|| o.ambient.as_ref().map(|a| (a.checkpoint_wav.clone(), a.finish_lap_wav.clone())));
        let (mut checkpoint, mut lap) = match &script {
            Some((c, l)) => checkpoint_sounds(Some(c), Some(l)),
            None => checkpoint_sounds(None, None),
        };
        if checkpoint != STOCK_CHECKPOINT && !m.has_sample(&checkpoint) {
            checkpoint = STOCK_CHECKPOINT.into();
        }
        if lap != STOCK_LAP && !m.has_sample(&lap) {
            lap = STOCK_LAP.into();
        }
        let mut pre: Vec<&str> = vec![&checkpoint, &lap, STOCK_CHECKPOINT, STOCK_LAP, "CRASH1"];
        pre.extend(o.hit_info.values().filter_map(|h| h.hit_sound.as_deref()));
        m.preload(&pre);
        let mut w = WorldAudio {
            ambient: o.ambient,
            checkpoint,
            lap,
            weather: o.weather,
            music: o.music,
            loops: Vec::new(),
            ambient_shot: None,
            ambient_left: f64::INFINITY,
            ambient_voice: None,
            last_ambient: None,
            music_voice: None,
            rain_voice: None,
            roof_voice: None,
            underwater: false,
            cockpit: false,
            covered: false,
            pending: Vec::new(),
            emitters: o.objects.into_iter().map(|e| Live { pos: e.position_ft, e, voice: None }).collect(),
            hit_info: o.hit_info,
            sounding: HashMap::new(),
            train_horn_at: -1e9,
            clock: 0.0,
            tag: o.tag,
            rng: crate::truck::Xorshift(seed | 1),
            events: Vec::new(),
        };
        w.schedule_ambient_shot();
        w.start_loops(m);
        w.start_rain(m);
        if !o.music_off {
            w.start_music(m);
        }
        w
    }

    fn random(&mut self) -> f64 {
        self.rng.draw()
    }

    fn start_loops(&mut self, m: &mut dyn Mixer) {
        for v in self.loops.drain(..) {
            m.stop(v);
        }
        let Some(a) = &self.ambient else { return };
        let picked: Vec<(String, f64)> =
            a.loops.iter().filter(|l| weather_mask_includes(l.weather_mask, self.weather as f64)).take(AMBIENT_LOOPS_MAX).map(|l| (l.wav.clone(), l.volume)).collect();
        for (wav, volume) in picked {
            let o = PlayOptions { random_start: true, ..PlayOptions::looped(volume.min(1.0)) }.tag(self.tag);
            if let Some(v) = m.play(&wav, &o) {
                self.loops.push(v);
            }
        }
    }

    fn start_rain(&mut self, m: &mut dyn Mixer) {
        stop(m, &mut self.rain_voice);
        if omc_rules::weather::plain_weather(self.weather) == 4 {
            self.rain_voice = m.play("RAIN4", &PlayOptions::looped(RAIN_LOOP_GAIN).tag(self.tag));
        }
    }

    /// The rain's pitch jitters each frame, lower under water; on the roof it drums only in the cockpit under open sky.
    fn step_rain(&mut self, m: &mut dyn Mixer) {
        if omc_rules::weather::plain_weather(self.weather) == 4 {
            let jitter = rain_jitter(&mut || self.rng.draw());
            if let Some(v) = self.rain_voice {
                m.set_rate(v, jitter * if self.underwater { RAIN_UNDERWATER_PITCH } else { 1.0 });
            }
        }
        let roof = rain_on_roof(self.weather, self.cockpit, self.underwater, self.covered);
        if roof && self.roof_voice.is_none() {
            self.roof_voice = m.play("RAINRF8", &PlayOptions::looped(roof_gain(RAIN_LOOP_GAIN)).tag(self.tag));
        } else if !roof && self.roof_voice.is_some() {
            stop(m, &mut self.roof_voice);
        }
        if let Some(v) = self.roof_voice {
            let jitter = rain_jitter(&mut || self.rng.draw());
            m.set_rate(v, jitter);
        }
    }

    fn start_music(&mut self, m: &mut dyn Mixer) {
        let Some(music) = self.music.clone() else { return };
        // A level may name a tracker module instead of a WAV loop; the module is raised to the engine's level.
        self.music_voice = if music.to_ascii_lowercase().ends_with(".mod") {
            m.play_mod(&music, &PlayOptions::looped(MOD_MUSIC_GAIN).bus(Bus::Music).tag(self.tag))
        } else {
            m.play(&music, &PlayOptions::looped(1.0).bus(Bus::Music).tag(self.tag))
        };
    }

    /// One weather-eligible ambient one-shot, its interval waited and its sound waited for before the next.
    fn schedule_ambient_shot(&mut self) {
        let weather = self.weather as f64;
        let eligible: Vec<MtmOneShotSound> = self
            .ambient
            .as_ref()
            .map(|a| a.one_shots.iter().filter(|s| weather_mask_includes(s.weather_mask, weather)).take(AMBIENT_SHOTS_MAX).cloned().collect())
            .unwrap_or_default();
        if eligible.is_empty() {
            self.ambient_shot = None;
            self.ambient_left = f64::INFINITY;
            return;
        }
        let fresh: Vec<&MtmOneShotSound> = eligible.iter().filter(|s| Some(s.wav.to_ascii_lowercase()) != self.last_ambient).collect();
        let choices: Vec<&MtmOneShotSound> = if fresh.is_empty() { eligible.iter().collect() } else { fresh };
        let k = ((self.random() * choices.len() as f64).floor() as usize).min(choices.len() - 1);
        let shot = choices[k].clone();
        self.ambient_left = next_delay(shot.timer_min, shot.timer_max, &mut || self.rng.draw());
        self.ambient_shot = Some(shot);
    }

    fn play_ambient_shot(&mut self, m: &mut dyn Mixer, listener: [f64; 3]) {
        let Some(shot) = self.ambient_shot.take() else { return };
        self.ambient_left = f64::INFINITY;
        self.last_ambient = Some(shot.wav.to_ascii_lowercase());
        let angle = self.random() * std::f64::consts::TAU;
        let distance = 150.0 + self.random() * 500.0;
        let at = [listener[0] + angle.sin() * distance, listener[1] + 20.0, listener[2] + angle.cos() * distance];
        self.ambient_voice = m.play(&shot.wav, &PlayOptions::gain(shot.volume.min(1.5)).at(Some(at)).tag(self.tag));
        if self.ambient_voice.is_none() {
            self.schedule_ambient_shot();
        }
    }

    fn update_emitters(&mut self, m: &mut dyn Mixer, listener: [f64; 3], moved: &HashMap<i64, [f64; 3]>) {
        for e in &mut self.emitters {
            if let Some(p) = moved.get(&e.e.sit_index) {
                e.pos = *p;
            }
        }
        // Crossing bells and horns answer trains only.
        let trains: Vec<[f64; 3]> = self.emitters.iter().filter(|e| e.e.moving && e.e.train).map(|e| e.pos).collect();
        for e in &mut self.emitters {
            let bell = is_bell(&e.e.sound);
            let active = match e.e.fall {
                Some(_) => near(listener, e.pos, 1000.0),
                None if bell => trains.iter().any(|t| near(*t, e.pos, 600.0)),
                None => near(listener, e.pos, if e.e.moving { 1500.0 } else { 700.0 }),
            };
            if active && e.voice.is_none() {
                let o = match e.e.fall {
                    // A waterfall: at its volume, heard further by its hearing.
                    Some((volume, hearing)) => PlayOptions { random_start: true, hearing, ..PlayOptions::looped(volume) },
                    None => PlayOptions { random_start: true, ..PlayOptions::looped(if bell { 0.8 } else { 0.9 }) },
                }
                .at(Some(e.pos))
                .tag(self.tag);
                e.voice = m.play(&e.e.sound, &o);
            } else if !active && e.voice.is_some() {
                stop(m, &mut e.voice);
            }
            if let Some(v) = e.voice {
                m.set_position(v, e.pos);
            }
        }
        for t in trains {
            if near(listener, t, 650.0) && self.clock - self.train_horn_at > 30.0 {
                self.train_horn_at = self.clock;
                let name = if self.random() < 0.5 { "TR-HORN" } else { "TR-HORN2" };
                m.play(name, &PlayOptions::gain(1.0).at(Some(t)).tag(self.tag));
                self.events.push(WorldEvent::Train);
            }
        }
    }

    /// One frame: `listener` the camera, game feet; `moved` the moving objects' places by SIT index. Returns what
    /// happened for the announcer.
    pub fn update(&mut self, m: &mut dyn Mixer, dt: f64, listener: [f64; 3], moved: &HashMap<i64, [f64; 3]>) -> Vec<WorldEvent> {
        self.clock += dt;
        self.update_emitters(m, listener, moved);
        self.step_rain(m);
        if let Some(v) = self.ambient_voice {
            if !m.playing(v) {
                self.ambient_voice = None;
                self.schedule_ambient_shot();
            }
        }
        if self.ambient_voice.is_none() && self.ambient_shot.is_some() {
            self.ambient_left -= dt;
            if self.ambient_left <= 0.0 {
                self.play_ambient_shot(m, listener);
            }
        }
        let mut thunder = 0;
        self.pending.retain_mut(|left| {
            *left -= dt;
            if *left <= 0.0 {
                thunder += 1;
                false
            } else {
                true
            }
        });
        for _ in 0..thunder {
            let k = ((self.random() * THUNDER.len() as f64).floor() as usize).min(THUNDER.len() - 1);
            m.play(THUNDER[k], &PlayOptions::gain(0.9).tag(self.tag));
        }
        self.sounding.retain(|_, v| m.playing(*v));
        std::mem::take(&mut self.events)
    }

    /// The weather changed (GOLD mode): the loops that depend on it start over.
    pub fn set_weather(&mut self, m: &mut dyn Mixer, weather: i32) {
        self.weather = weather;
        self.start_loops(m);
        self.start_rain(m);
        if self.ambient_voice.is_none() {
            self.schedule_ambient_shot();
        }
    }

    /// Where the listener is each frame: under water, in the cockpit view, under cover (a deck, a tunnel's roof).
    pub fn set_listener(&mut self, underwater: bool, cockpit: bool, covered: bool) {
        self.underwater = underwater;
        self.cockpit = cockpit;
        self.covered = covered;
    }

    /// Lightning flashed: the thunder follows after a moment.
    pub fn thunder(&mut self) {
        let delay = 0.4 + self.random() * 2.2;
        self.pending.push(delay);
    }

    /// A truck touched an object: the object's own sound, from where it is, not again while its last one plays (the
    /// game asks whether the object's last sound still plays, 0x428bc0); `speed` how fast the truck closed on it.
    pub fn hit(&mut self, m: &mut dyn Mixer, sit_index: i64, speed: f64, position: [f64; 3], source_under: bool, echo: &[EchoTap]) {
        let Some(info) = self.hit_info.get(&sit_index) else { return };
        if speed.is_nan() || speed < HIT_MIN_SPEED || self.sounding.get(&sit_index).is_some_and(|v| m.playing(*v)) {
            return;
        }
        let Some(sound) = object_hit_sound(info.hit_sound.as_deref(), info.kind) else { return };
        if sound.name.to_ascii_lowercase().starts_with("cowpain") {
            self.events.push(WorldEvent::Cow);
        }
        let mix = underwater_mix(source_under, self.underwater);
        let o = PlayOptions::gain(sound.gain.min(2.5) * mix.gain).rate(mix.rate).at(Some(position)).echo(echo).tag(self.tag);
        if let Some(v) = m.play(&sound.name, &o) {
            self.sounding.insert(sit_index, v);
        }
    }

    /// Two trucks met (0x429cb0): `crash1` from `position` (None: the player's own truck, heard in the cab), at the
    /// world one-shots' under-water mix.
    pub fn crash(&mut self, m: &mut dyn Mixer, position: Option<[f64; 3]>, source_under: bool, echo: &[EchoTap]) {
        let sound = truck_crash_sound(&mut || self.rng.draw());
        let mix = underwater_mix(source_under, self.underwater);
        let rate = sound.rate * if self.underwater { UNDERWATER_PITCH } else { 1.0 };
        m.play(sound.name, &PlayOptions::gain(sound.gain * mix.gain).rate(rate).at(position).echo(echo).tag(self.tag));
    }

    /// The jukebox started or stopped: the track's music stops for it, or comes back after it.
    pub fn refresh_music(&mut self, m: &mut dyn Mixer, music_off: bool) {
        if music_off {
            stop(m, &mut self.music_voice);
        } else if self.music_voice.is_none() {
            self.start_music(m);
        }
    }

    pub fn checkpoint(&mut self, m: &mut dyn Mixer) {
        let name = self.checkpoint.clone();
        m.play(&name, &PlayOptions::gain(cue_gain(&name)).tag(self.tag));
    }

    pub fn lap_done(&mut self, m: &mut dyn Mixer) {
        let name = self.lap.clone();
        m.play(&name, &PlayOptions::gain(cue_gain(&name)).tag(self.tag));
    }

    pub fn dispose(&mut self, m: &mut dyn Mixer) {
        for v in self.loops.drain(..) {
            m.stop(v);
        }
        stop(m, &mut self.music_voice);
        stop(m, &mut self.rain_voice);
        stop(m, &mut self.roof_voice);
        stop(m, &mut self.ambient_voice);
        for e in &mut self.emitters {
            stop(m, &mut e.voice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;

    fn hits() -> HashMap<i64, HitInfo> {
        HashMap::from([(52, HitInfo { hit_sound: Some("SCREAMX.WAV".into()), kind: 3 })])
    }

    #[test]
    fn a_scripts_missing_wav_gives_way_to_the_stock_one() {
        let mut m = RecordingMixer::new();
        m.missing.insert("CUSTOM1.WAV".into());
        m.missing.insert("CUSTOM2.WAV".into());
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { cues: Some(("custom1.wav".into(), "custom2.wav".into())), ..Default::default() }, 1);
        w.checkpoint(&mut m);
        w.lap_done(&mut m);
        assert_eq!(m.names(), [STOCK_CHECKPOINT, STOCK_LAP]);
    }

    #[test]
    fn cues_at_the_games_gains() {
        let mut m = RecordingMixer::new();
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { cues: Some(("scream4.wav".into(), "check2.wav".into())), ..Default::default() }, 1);
        w.checkpoint(&mut m);
        w.lap_done(&mut m);
        let played: Vec<(String, f64)> = m.plays.iter().map(|p| (p.name.clone(), p.options.gain)).collect();
        assert_eq!(played, [("scream4.wav".to_string(), 8.0), ("check2.wav".to_string(), 1.7)]);
    }

    #[test]
    fn an_object_sounds_again_only_once_its_last_sound_has_finished() {
        let mut m = RecordingMixer::new();
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { hit_info: hits(), ..Default::default() }, 1);
        w.hit(&mut m, 52, 20.0, [0.0; 3], false, &[]);
        for _ in 0..300 {
            w.update(&mut m, 1.0 / 60.0, [0.0; 3], &HashMap::new());
            w.hit(&mut m, 52, 20.0, [0.0; 3], false, &[]);
        }
        assert_eq!(m.names(), ["SCREAMX"]);
        let id = m.plays[0].id;
        m.end(id);
        w.update(&mut m, 1.0 / 60.0, [0.0; 3], &HashMap::new());
        w.hit(&mut m, 52, 20.0, [0.0; 3], false, &[]);
        assert_eq!(m.names(), ["SCREAMX", "SCREAMX"]);
        w.hit(&mut m, 53, 20.0, [0.0; 3], false, &[]);
        assert_eq!(m.plays.len(), 2, "an object with no sound of its own plays nothing");
    }

    #[test]
    fn resting_against_an_object_does_not_set_it_off() {
        let mut m = RecordingMixer::new();
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { hit_info: hits(), ..Default::default() }, 1);
        w.hit(&mut m, 52, 0.0, [0.0; 3], false, &[]);
        w.hit(&mut m, 52, HIT_MIN_SPEED / 2.0, [0.0; 3], false, &[]);
        assert!(m.plays.is_empty());
        w.hit(&mut m, 52, HIT_MIN_SPEED, [0.0; 3], false, &[]);
        assert_eq!(m.names(), ["SCREAMX"]);
    }

    #[test]
    fn the_crash_at_the_under_water_mix() {
        let mut m = RecordingMixer::new();
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions::default(), 1);
        w.crash(&mut m, Some([1.0, 2.0, 3.0]), false, &[]);
        let p = m.plays.last().unwrap().clone();
        assert_eq!((p.name.as_str(), p.options.gain, p.options.position), ("CRASH1", 1.3, Some([1.0, 2.0, 3.0])));
        assert!(p.options.rate >= 0.9 && p.options.rate <= 1.1);
        w.set_listener(true, false, false);
        w.crash(&mut m, None, false, &[]);
        let p = m.plays.last().unwrap();
        assert!((p.options.gain - 1.3 * 0.2).abs() < 1e-9);
        assert!(p.options.rate < 1.0);
    }

    #[test]
    fn rain_music_and_the_roof() {
        let mut m = RecordingMixer::new();
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { weather: 4, music: Some("FARM.WAV".into()), ..Default::default() }, 1);
        assert!(m.names().contains(&"RAIN4".to_string()));
        assert!(m.plays.iter().any(|p| p.name == "FARM.WAV" && p.options.bus == Bus::Music && p.options.looped));
        w.set_listener(false, true, false);
        w.update(&mut m, 0.016, [0.0; 3], &HashMap::new());
        assert!(m.names().contains(&"RAINRF8".to_string()));
        w.refresh_music(&mut m, true);
        let music = m.plays.iter().find(|p| p.name == "FARM.WAV").unwrap().id;
        assert!(!m.playing(music));
    }

    #[test]
    fn a_train_rings_the_bell_and_honks() {
        let mut m = RecordingMixer::new();
        let objects = vec![
            Emitter { sit_index: 1, position_ft: [0.0; 3], sound: "TRAIN1".into(), moving: true, train: true, fall: None },
            Emitter { sit_index: 2, position_ft: [100.0, 0.0, 0.0], sound: "CROSSBEL".into(), moving: false, train: false, fall: None },
        ];
        let mut w = WorldAudio::new(&mut m, WorldAudioOptions { objects, ..Default::default() }, 1);
        let events = w.update(&mut m, 31.0, [10.0, 0.0, 0.0], &HashMap::new());
        let names = m.names();
        assert!(names.contains(&"TRAIN1".to_string()) && names.contains(&"CROSSBEL".to_string()));
        assert!(names.iter().any(|n| n.starts_with("TR-HORN")));
        assert_eq!(events, [WorldEvent::Train]);
    }
}
