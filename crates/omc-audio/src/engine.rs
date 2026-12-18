//! The game's mixer on kira, ported from OpenMTM2 `src/audio/audio-engine.js`: master, effects, music and announcer
//! channels with the settings' volumes, a sample cache read from the install (`SOUND\*.WAV`, or an `.OGG` or `.MP3`
//! that replaces one, with their `.KLP` loop points), looping and one-shot voices, and positioned voices whose level
//! falls with distance over the audible range (game/sound-model.js `attenuation`), of which only the loudest 16 effects
//! sound (`cull_voices`). Panning is from the listener's facing, as the browser's equal-power panner gives it.
//!
//! Departures, each the platform's:
//! - A sample is decoded the first time it is asked for, synchronously (kira's symphonia decoders stand where the
//!   browser's `decodeAudioData` stands), so a one-shot is never late and the stale one-shot rule has nothing to drop.
//! - The echo's taps are delayed copies of the voice rather than delay lines: the same sound, the same delays and
//!   levels.
//! - Community Patch 3's announcer on the centre speaker: kira mixes to stereo, where the JS also leaves the voice
//!   unpositioned, so it is centred.
//! - The DANCE code's oscilloscope tap and the debug play log are not ported (no cheat display yet).

use crate::mixer::{Bus, Mixer, Pcm, PlayOptions, SampleSource, Tag, VoiceId};
use crate::settings::Volumes;
use kira::backend::mock::{MockBackend, MockBackendSettings};
use kira::effect::compressor::CompressorBuilder;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle, StaticSoundSettings};
use kira::sound::{EndPosition, PlaybackPosition, PlaybackState, Region};
use kira::track::{MainTrackBuilder, TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Frame, Panning, StartTime, Tween};
use omc_rules::sound_model::{attenuation, cull_voices, loop_seconds, EchoTap, ECHO_MAX_DELAY_S, MAX_VOICES, UNDERWATER_MASTER};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The effects sit under the music by this much, so the many voices of a race do not bury it.
const EFFECTS_TRIM: f64 = 0.5;
const MUSIC_TRIM: f64 = 1.4;
const MAX_SAME_ONE_SHOT: usize = 3;
const MIN_REPEAT_S: f64 = 0.08;
/// The mixer's level changes are smoothed over this (the JS's `setTargetAtTime(.., 0.04)`).
const FADE: Duration = Duration::from_millis(40);

/// A tween of `FADE`.
fn fade() -> Tween {
    Tween { duration: FADE, ..Default::default() }
}

/// An amplitude as kira's decibels; 0 and below is silence.
pub fn decibels(amplitude: f64) -> Decibels {
    if amplitude <= 1e-5 {
        Decibels::SILENCE
    } else {
        Decibels((20.0 * amplitude.log10()) as f32)
    }
}

enum Manager {
    Device(Box<AudioManager<DefaultBackend>>),
    Mock(Box<AudioManager<MockBackend>>),
}

impl Manager {
    fn add_sub_track(&mut self, b: TrackBuilder) -> Option<TrackHandle> {
        match self {
            Manager::Device(m) => m.add_sub_track(b).ok(),
            Manager::Mock(m) => m.add_sub_track(b).ok(),
        }
    }
    fn set_main_volume(&mut self, v: Decibels) {
        match self {
            Manager::Device(m) => m.main_track().set_volume(v, Tween::default()),
            Manager::Mock(m) => m.main_track().set_volume(v, Tween::default()),
        }
    }
}

/// A decoded sample and its loop region in seconds.
struct Sample {
    data: StaticSoundData,
    loop_s: Option<(f64, f64)>,
}

struct Tap {
    handle: StaticSoundHandle,
    tap: EchoTap,
}

struct Voice {
    handle: StaticSoundHandle,
    /// The sample's name (the debug play log).
    name: Arc<str>,
    taps: Vec<Tap>,
    /// The sound the taps copy, its loop, and where it started.
    data: StaticSoundData,
    region: Option<LoopFrames>,
    start_at: f64,
    base: f64,
    rate: f64,
    position: Option<[f64; 3]>,
    hearing: f64,
    bus: Bus,
    looped: bool,
    kept: bool,
    tag: Tag,
    stopped: bool,
}

impl Voice {
    fn mixed(&self) -> bool {
        self.bus == Bus::Effects
    }
}

/// The listener: game feet, and its forward and up directions in game axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listener {
    pub position: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
}

impl Default for Listener {
    fn default() -> Self {
        Listener { position: [0.0; 3], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0] }
    }
}

/// The game's sound: one per app, shared by the menus and the races (`context.menuAudio`).
pub struct Audio {
    manager: Option<Manager>,
    effects: Option<TrackHandle>,
    music: Option<TrackHandle>,
    commentary: Option<TrackHandle>,
    source: Box<dyn SampleSource>,
    samples: HashMap<String, Option<Arc<Sample>>>,
    voices: HashMap<VoiceId, Voice>,
    next: u64,
    shots: HashMap<String, Vec<(f64, f64)>>,
    listener: Listener,
    range: f64,
    mixing: bool,
    volumes: Volumes,
    ducked: bool,
    effects_paused: bool,
    underwater: bool,
    clock: Instant,
    random: u64,
    /// Seconds of output the mock backend still owes (`pump_mock`).
    mock_owed: f64,
    /// Loops that ended without being stopped (the trace; always 0 unless a loop runs off its sample).
    loops_lost: usize,
}

fn key_of(name: &str) -> String {
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name).to_ascii_uppercase();
    for ext in [".WAV", ".MP3", ".OGG"] {
        if let Some(stem) = base.strip_suffix(ext) {
            return stem.to_string();
        }
    }
    base
}

impl Audio {
    /// The mixer on the default output device; silent (every play None) when there is none.
    pub fn new(source: Box<dyn SampleSource>, volumes: Volumes) -> Audio {
        let manager = AudioManager::<DefaultBackend>::new(Self::settings()).ok().map(|m| Manager::Device(Box::new(m)));
        Self::with(manager, source, volumes)
    }

    /// The mixer on kira's mock backend: nothing reaches a speaker (tests).
    pub fn mock(source: Box<dyn SampleSource>, volumes: Volumes) -> Audio {
        let s = AudioManagerSettings::<MockBackend> {
            backend_settings: MockBackendSettings { sample_rate: 48000 },
            main_track_builder: Self::main_track(),
            ..Default::default()
        };
        let manager = AudioManager::<MockBackend>::new(s).ok().map(|m| Manager::Mock(Box::new(m)));
        Self::with(manager, source, volumes)
    }

    /// No output at all (`createSilentAudio`).
    pub fn silent() -> Audio {
        Self::with(None, Box::new(crate::mixer::NoSamples), Volumes::default())
    }

    fn main_track() -> MainTrackBuilder {
        // The last stage only catches the sum's peaks.
        MainTrackBuilder::new().with_effect(
            CompressorBuilder::new().threshold(-2.0).ratio(20.0).attack_duration(Duration::from_millis(2)).release_duration(Duration::from_millis(100)),
        )
    }

    fn settings() -> AudioManagerSettings<DefaultBackend> {
        AudioManagerSettings { main_track_builder: Self::main_track(), ..Default::default() }
    }

    fn with(mut manager: Option<Manager>, source: Box<dyn SampleSource>, volumes: Volumes) -> Audio {
        let (mut effects, mut music, mut commentary) = (None, None, None);
        if let Some(m) = manager.as_mut() {
            // The effects' compressor keeps many loud voices from clipping, and squeezes only them.
            effects = m.add_sub_track(TrackBuilder::new().with_effect(
                CompressorBuilder::new().threshold(-12.0).ratio(6.0).attack_duration(Duration::from_millis(3)).release_duration(Duration::from_millis(250)),
            ));
            music = m.add_sub_track(TrackBuilder::new());
            commentary = m.add_sub_track(TrackBuilder::new());
        }
        let mut a = Audio {
            manager,
            effects,
            music,
            commentary,
            source,
            samples: HashMap::new(),
            voices: HashMap::new(),
            next: 0,
            shots: HashMap::new(),
            listener: Listener::default(),
            range: 1000.0,
            mixing: false,
            volumes: Volumes::default(),
            ducked: false,
            effects_paused: false,
            underwater: false,
            clock: Instant::now(),
            random: 0x2545_f491_4f6c_dd1d,
            mock_owed: 0.0,
            loops_lost: 0,
        };
        a.set_volumes(volumes);
        a
    }

    /// Whether sound reaches an output.
    pub fn has_output(&self) -> bool {
        self.manager.is_some()
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    fn rand(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        (self.random >> 11) as f64 / (1u64 << 53) as f64
    }

    /// The settings' volumes (`setVolumes`): master, effects and music, mute.
    pub fn set_volumes(&mut self, v: Volumes) {
        self.volumes = v;
        let level = |x: f64| x.clamp(0.0, 1.0);
        let master = if v.muted { 0.0 } else { level(v.master) * if self.underwater { UNDERWATER_MASTER } else { 1.0 } };
        let effects = if self.effects_paused { 0.0 } else { level(v.effects) * EFFECTS_TRIM * if self.ducked { 0.35 } else { 1.0 } };
        let music = (level(v.music) * MUSIC_TRIM).min(1.5) * if self.ducked { 0.25 } else { 1.0 };
        let commentary = if self.effects_paused { 0.0 } else { level(v.effects) };
        if let Some(m) = self.manager.as_mut() {
            m.set_main_volume(decibels(master));
        }
        for (track, gain) in [(&mut self.effects, effects), (&mut self.music, music), (&mut self.commentary, commentary)] {
            if let Some(t) = track.as_mut() {
                t.set_volume(decibels(gain), Tween::default());
            }
        }
    }

    pub fn volumes(&self) -> Volumes {
        self.volumes
    }

    /// The race is paused or goes on: while paused the effects and the voice are silent and the music plays on.
    pub fn set_effects_paused(&mut self, on: bool) {
        self.effects_paused = on;
        self.set_volumes(self.volumes);
    }

    /// The listener goes under water or comes up: the master level drops to `UNDERWATER_MASTER` and back (0x41bbd0).
    pub fn set_underwater(&mut self, on: bool) {
        if self.underwater == on {
            return;
        }
        self.underwater = on;
        self.set_volumes(self.volumes);
    }

    /// The audible range in feet, which the weather sets (`soundRange`).
    pub fn set_range(&mut self, feet: f64) {
        self.range = feet;
    }

    /// Forget every decoded sample (the mounted archives changed).
    pub fn clear_samples(&mut self) {
        self.samples.clear();
    }

    /// Change where sounds are read from (the mounted archives changed).
    pub fn set_source(&mut self, source: Box<dyn SampleSource>) {
        self.source = source;
        self.samples.clear();
    }

    fn sample(&mut self, name: &str) -> Option<Arc<Sample>> {
        let key = key_of(name);
        if let Some(s) = self.samples.get(&key) {
            return s.clone();
        }
        let decoded = self.decode(name);
        self.samples.insert(key, decoded.clone());
        decoded
    }

    fn decode(&self, name: &str) -> Option<Arc<Sample>> {
        let from = |file: crate::mixer::SoundFile| -> Option<Arc<Sample>> {
            let data = StaticSoundData::from_cursor(Cursor::new(file.bytes)).ok()?;
            // A header-only WAV (Shenandoah's SHENANDO.WAV is 60 bytes with an empty data chunk) decodes to no frames;
            // kira's looped transport would spin forever on a zero-length loop, so treat it as unplayable.
            if data.frames.is_empty() {
                return None;
            }
            let duration = data.duration().as_secs_f64();
            let loop_s = loop_seconds(file.klp, duration, file.source_rate.map(f64::from), data.sample_rate as f64).map(|r| (r.start, r.end));
            Some(Arc::new(Sample { data, loop_s }))
        };
        let file = self.source.sound(name, false)?;
        let was_wav = file.format == "wav";
        // An OGG or MP3 that does not decode gives way to the game's WAV.
        from(file).or_else(|| if was_wav { None } else { self.source.sound(name, true).and_then(from) })
    }

    fn level_of(&self, v: &Voice) -> f64 {
        let Some(p) = v.position else { return v.base };
        let l = self.listener.position;
        let d = ((p[0] - l[0]).powi(2) + (p[1] - l[1]).powi(2) + (p[2] - l[2]).powi(2)).sqrt();
        // A voice's hearing stretches the fade, and the sound still ends at the range.
        if d >= self.range {
            0.0
        } else {
            v.base * attenuation(d, self.range * v.hearing * v.hearing)
        }
    }

    /// The equal-power pan of a game-feet point for the listener: -1 left .. 1 right.
    fn pan_of(&self, p: Option<[f64; 3]>) -> f64 {
        let Some(p) = p else { return 0.0 };
        let l = self.listener;
        // In the scene's axes (z mirrored), right = forward x up.
        let f = [l.forward[0], l.forward[1], -l.forward[2]];
        let u = [l.up[0], l.up[1], -l.up[2]];
        let right = [f[1] * u[2] - f[2] * u[1], f[2] * u[0] - f[0] * u[2], f[0] * u[1] - f[1] * u[0]];
        let d = [p[0] - l.position[0], p[1] - l.position[1], -(p[2] - l.position[2])];
        let (dn, rn) = (norm(d), norm(right));
        if dn < 1e-6 || rn < 1e-9 {
            return 0.0;
        }
        ((d[0] * right[0] + d[1] * right[1] + d[2] * right[2]) / (dn * rn)).clamp(-1.0, 1.0)
    }

    fn track(&mut self, bus: Bus) -> Option<&mut TrackHandle> {
        match bus {
            Bus::Effects => self.effects.as_mut(),
            Bus::Music => self.music.as_mut(),
            Bus::Commentary => self.commentary.as_mut(),
        }
    }

    fn start(&mut self, name: &str, data: StaticSoundData, loop_s: Option<(f64, f64)>, o: &PlayOptions) -> Option<VoiceId> {
        let mut settings = StaticSoundSettings::new().playback_rate(o.rate.max(1e-3));
        let mut start_at = o.offset_s.max(0.0);
        let frames = data.frames.len();
        if frames == 0 {
            return None;
        }
        let region = if o.looped { Some(loop_frames(loop_s, data.sample_rate, frames)) } else { None };
        if let Some(r) = region {
            settings = settings.loop_region(r.region());
            if o.random_start {
                // Inside the loop, as the game starts its engine samples (a start in the attack would replay it).
                let (from, to) = r.frames();
                start_at = (from as f64 + self.rand() * (to - from) as f64) / data.sample_rate.max(1) as f64;
            }
        }
        settings = settings.start_position(start_at);
        let mut v = Voice {
            handle: self.track_play(o.bus, data.with_settings(settings))?,
            name: name.into(),
            taps: Vec::new(),
            data,
            region,
            start_at,
            base: o.gain,
            rate: o.rate,
            position: o.position,
            hearing: o.hearing,
            bus: o.bus,
            looped: o.looped,
            kept: false,
            tag: o.tag,
            stopped: false,
        };
        let level = self.level_of(&v);
        let pan = self.pan_of(v.position);
        v.handle.set_volume(decibels(level), Tween { duration: Duration::ZERO, ..Default::default() });
        v.handle.set_panning(Panning(pan as f32), Tween { duration: Duration::ZERO, ..Default::default() });
        self.next += 1;
        let id = VoiceId(self.next);
        self.voices.insert(id, v);
        if !o.echo.is_empty() {
            self.set_echo(id, &o.echo);
        }
        Some(id)
    }

    fn track_play(&mut self, bus: Bus, data: StaticSoundData) -> Option<StaticSoundHandle> {
        self.track(bus)?.play(data).ok()
    }

    /// Place the listener (the camera) and mix: each positioned voice's level by its distance, the loudest 16 effects
    /// kept (`setListener` and `mix`). Called once a frame in a race.
    pub fn set_listener(&mut self, l: Listener) {
        self.listener = l;
        self.mixing = true;
        self.mix();
    }

    fn mix(&mut self) {
        self.reap();
        let ids: Vec<VoiceId> = self.voices.iter().filter(|(_, v)| v.mixed() && !v.stopped).map(|(id, _)| *id).collect();
        let levels: Vec<f64> = ids.iter().map(|id| self.level_of(&self.voices[id])).collect();
        let held: Vec<bool> = ids.iter().map(|id| self.voices[id].kept).collect();
        let keep = cull_voices(&levels, MAX_VOICES, &held);
        let pans: Vec<f64> = ids.iter().map(|id| self.pan_of(self.voices[id].position)).collect();
        for (k, id) in ids.iter().enumerate() {
            let v = self.voices.get_mut(id).expect("listed");
            v.kept = keep[k];
            let level = if keep[k] { levels[k] } else { 0.0 };
            v.handle.set_volume(decibels(level), fade());
            v.handle.set_panning(Panning(pans[k] as f32), fade());
            for t in &mut v.taps {
                t.handle.set_volume(decibels(tap_level(level, t.tap)), fade());
                t.handle.set_panning(Panning(pans[k] as f32), fade());
            }
        }
    }

    /// Forget the voices that have ended.
    fn reap(&mut self) {
        let lost = &mut self.loops_lost;
        self.voices.retain(|_, v| {
            let ended = v.stopped || v.handle.state() == PlaybackState::Stopped;
            // A loop ends only when stopped; one that ran off its sample is counted for the trace.
            if ended && v.looped && !v.stopped {
                *lost += 1;
            }
            if ended {
                for t in &mut v.taps {
                    t.handle.stop(Tween::default());
                }
            }
            !ended
        });
    }

    /// For debugging: the voices playing.
    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Plays `seconds` of output on kira's mock backend, as a device would (the hidden runs' audio trace, so their
    /// sounds end and free their places as heard ones do). Nothing on a real device.
    pub fn pump_mock(&mut self, seconds: f64) {
        if !matches!(self.manager, Some(Manager::Mock(_))) {
            return;
        }
        // 48 kHz in kira's buffers of 128 frames.
        self.mock_owed += seconds.max(0.0) * 48000.0 / 128.0;
        let n = self.mock_owed.floor();
        self.mock_owed -= n;
        self.process_mock(n as usize);
    }

    /// For debugging: the live voices by bus and the mixer tracks' sounds against their capacity, then each live voice
    /// (name, looped, level), as one line.
    pub fn trace(&self) -> String {
        let track = |t: &Option<TrackHandle>| t.as_ref().map(|t| format!("{}/{}", t.num_sounds(), t.sound_capacity())).unwrap_or_else(|| "-".into());
        let mut names: Vec<String> = self
            .voices
            .values()
            .filter(|v| !v.stopped)
            .map(|v| format!("{}{}{}", v.name, if v.looped { "~" } else { "" }, if v.taps.is_empty() { String::new() } else { format!("+{}", v.taps.len()) }))
            .collect();
        names.sort();
        format!(
            "voices {} loops lost {} | kira effects {} music {} commentary {} | {}",
            self.voices.len(),
            self.loops_lost,
            track(&self.effects),
            track(&self.music),
            track(&self.commentary),
            names.join(" ")
        )
    }

    /// Steps kira's mock backend by `frames` buffers (tests only; nothing else plays through it).
    pub fn process_mock(&mut self, buffers: usize) {
        if let Some(Manager::Mock(m)) = self.manager.as_mut() {
            for _ in 0..buffers {
                m.backend_mut().on_start_processing();
                m.backend_mut().process();
            }
        }
    }

    fn sync_voice(&mut self, id: VoiceId) {
        let Some(v) = self.voices.get(&id) else { return };
        let level = self.level_of(v);
        let pan = self.pan_of(v.position);
        let v = self.voices.get_mut(&id).expect("there");
        v.handle.set_volume(decibels(level), fade());
        v.handle.set_panning(Panning(pan as f32), fade());
        for t in &mut v.taps {
            t.handle.set_volume(decibels(tap_level(level, t.tap)), fade());
            t.handle.set_panning(Panning(pan as f32), fade());
        }
    }
}

/// A loop in whole frames of the decoded sample, `start..end`, end exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LoopFrames {
    start: usize,
    end: usize,
    /// Frames in the sample.
    len: usize,
}

impl LoopFrames {
    fn frames(self) -> (usize, usize) {
        (self.start, self.end)
    }

    /// As kira's region; a loop to the last frame is to the end of the audio.
    fn region(self) -> Region {
        Region {
            start: PlaybackPosition::Samples(self.start),
            end: if self.end >= self.len { EndPosition::EndOfAudio } else { EndPosition::Custom(PlaybackPosition::Samples(self.end)) },
        }
    }
}

/// A loop in seconds (or the whole sample) as frames held inside the sample. The KLP's seconds can end a frame past the
/// sample (`loop_seconds` rounds the length up): the browser's `loopEnd` past the buffer loops at its end, and kira's
/// would play off the end and stop the voice, so the end is held to the last frame as Web Audio holds it.
fn loop_frames(loop_s: Option<(f64, f64)>, rate: u32, len: usize) -> LoopFrames {
    let at = |s: f64| ((s * rate as f64).round().max(0.0) as usize).min(len);
    let (start, end) = loop_s.map_or((0, len), |(a, b)| (at(a), at(b)));
    if start < end {
        LoopFrames { start, end, len }
    } else {
        LoopFrames { start: 0, end: len, len }
    }
}

/// A tap's level for a voice at `level`, the result held to 1 as the game's mixer holds it.
fn tap_level(level: f64, tap: EchoTap) -> f64 {
    if level > 0.0 {
        level * tap.gain.min(1.0 / level)
    } else {
        0.0
    }
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// PCM as kira's sound data.
pub fn pcm_data(pcm: &Pcm) -> StaticSoundData {
    let frames: Vec<Frame> = if pcm.channels >= 2 {
        let c = pcm.channels as usize;
        pcm.samples.chunks_exact(c).map(|s| Frame::new(s[0], s[1])).collect()
    } else {
        pcm.samples.iter().map(|&s| Frame::from_mono(s)).collect()
    };
    StaticSoundData { sample_rate: pcm.rate.max(1), frames: frames.into(), settings: StaticSoundSettings::default(), slice: None }
}

impl Mixer for Audio {
    fn play(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId> {
        self.manager.as_ref()?;
        // A one-shot is not started again at once, nor more than three at a time (the mixer's own limit is 16 in all).
        let key = name.to_ascii_uppercase();
        let guarded = !o.looped && o.bus == Bus::Effects;
        let now = self.now();
        if guarded {
            let mine = self.shots.entry(key.clone()).or_default();
            mine.retain(|(_, end)| *end > now);
            if mine.len() >= MAX_SAME_ONE_SHOT || mine.last().is_some_and(|(start, _)| now - start < MIN_REPEAT_S) {
                return None;
            }
        }
        let sample = self.sample(name)?;
        let id = self.start(name, sample.data.clone(), sample.loop_s, o)?;
        if guarded {
            let end = now + sample.data.duration().as_secs_f64() / o.rate.max(1e-3);
            self.shots.entry(key).or_default().push((now, end));
        }
        Some(id)
    }

    fn play_pcm(&mut self, pcm: Arc<Pcm>, o: &PlayOptions) -> Option<VoiceId> {
        self.manager.as_ref()?;
        let data = pcm_data(&pcm);
        let loop_s = pcm.loop_from_frame.map(|f| (f as f64 / pcm.rate.max(1) as f64, pcm.duration()));
        self.start("(pcm)", data, loop_s, o)
    }

    fn play_mod(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId> {
        self.manager.as_ref()?;
        let pcm = self.module_pcm(name)?;
        self.play_pcm(pcm, &PlayOptions { looped: true, ..o.clone() })
    }

    fn module_pcm(&mut self, name: &str) -> Option<Arc<Pcm>> {
        let bytes = self.source.module(name)?;
        let song = openphotex::audio::module::parse_mod(&bytes).ok().flatten()?;
        let out = openphotex::audio::module::render_mod(&song, openphotex::audio::module::RenderModOptions { sample_rate: 44100.0, ..Default::default() });
        let samples: Vec<f32> = out.left.iter().zip(&out.right).flat_map(|(l, r)| [*l, *r]).collect();
        Some(Arc::new(Pcm { rate: out.sample_rate as u32, channels: 2, samples, loop_from_frame: Some(out.loop_start_frame) }))
    }

    fn duration(&self, id: VoiceId) -> Option<f64> {
        self.voices.get(&id).map(|v| v.data.duration().as_secs_f64())
    }

    fn clip(&mut self, name: &str) -> Option<Arc<Pcm>> {
        let s = self.sample(name)?;
        let samples: Vec<f32> = s.data.frames.iter().flat_map(|f| [f.left, f.right]).collect();
        Some(Arc::new(Pcm { rate: s.data.sample_rate, channels: 2, samples, loop_from_frame: None }))
    }

    fn has_sample(&mut self, name: &str) -> bool {
        self.sample(name).is_some()
    }

    fn set_gain(&mut self, id: VoiceId, gain: f64) {
        let Some(v) = self.voices.get_mut(&id) else { return };
        v.base = gain;
        // Once the race feeds the listener every frame, the mix alone sets each effect's level.
        if !self.mixing || !v.mixed() {
            self.sync_voice(id);
        }
    }

    fn set_rate(&mut self, id: VoiceId, rate: f64) {
        let Some(v) = self.voices.get_mut(&id) else { return };
        v.rate = rate;
        let r = rate.max(1e-3);
        v.handle.set_playback_rate(r, fade());
        for t in &mut v.taps {
            t.handle.set_playback_rate(r, fade());
        }
    }

    fn set_position(&mut self, id: VoiceId, p: [f64; 3]) {
        let Some(v) = self.voices.get_mut(&id) else { return };
        if v.position.is_none() {
            return;
        }
        v.position = Some(p);
        if !self.mixing || !v.mixed() {
            self.sync_voice(id);
        }
    }

    fn set_echo(&mut self, id: VoiceId, echo: &[EchoTap]) {
        let now = self.now();
        let level = match self.voices.get(&id) {
            Some(v) => self.level_of(v),
            None => return,
        };
        let pan = self.voices.get(&id).map(|v| self.pan_of(v.position)).unwrap_or(0.0);
        let want: Vec<EchoTap> = echo.iter().copied().filter(|t| t.gain > 0.0 && t.delay_s <= ECHO_MAX_DELAY_S).collect();
        let (bus, same) = {
            let v = &self.voices[&id];
            (v.bus, v.taps.len() == want.len() && v.taps.iter().zip(&want).all(|(a, b)| a.tap.delay_s == b.delay_s))
        };
        if same {
            let v = self.voices.get_mut(&id).expect("there");
            for (t, w) in v.taps.iter_mut().zip(&want) {
                t.tap = *w;
                t.handle.set_volume(decibels(tap_level(level, *w)), fade());
            }
            return;
        }
        // The taps start over: each a copy of the voice, that many seconds behind it.
        let (data, region, rate, start_at) = {
            let v = self.voices.get_mut(&id).expect("there");
            for t in &mut v.taps {
                t.handle.stop(Tween::default());
            }
            v.taps.clear();
            (v.data.clone(), v.region, v.rate, v.start_at)
        };
        let _ = now;
        let mut taps = Vec::new();
        for w in want {
            let mut settings = StaticSoundSettings::new()
                .playback_rate(rate.max(1e-3))
                .start_time(StartTime::Delayed(Duration::from_secs_f64(w.delay_s)))
                .start_position(start_at)
                .volume(decibels(tap_level(level, w)))
                .panning(Panning(pan as f32));
            if let Some(r) = region {
                settings = settings.loop_region(r.region());
            }
            if let Some(handle) = self.track_play(bus, data.with_settings(settings)) {
                taps.push(Tap { handle, tap: w });
            }
        }
        if let Some(v) = self.voices.get_mut(&id) {
            v.taps = taps;
        }
    }

    fn stop(&mut self, id: VoiceId) {
        if let Some(mut v) = self.voices.remove(&id) {
            v.stopped = true;
            v.handle.stop(Tween::default());
            for t in &mut v.taps {
                t.handle.stop(Tween::default());
            }
        }
    }

    fn playing(&self, id: VoiceId) -> bool {
        self.voices.get(&id).is_some_and(|v| !v.stopped && v.handle.state() != PlaybackState::Stopped)
    }

    fn position(&self, id: VoiceId) -> Option<f64> {
        self.voices.get(&id).map(|v| v.handle.position())
    }

    fn preload(&mut self, names: &[&str]) {
        for n in names {
            if !n.is_empty() {
                let _ = self.sample(n);
            }
        }
    }

    fn set_ducking(&mut self, on: bool) {
        self.ducked = on;
        self.set_volumes(self.volumes);
    }

    fn stop_tag(&mut self, tag: Tag) {
        let ids: Vec<VoiceId> = self.voices.iter().filter(|(_, v)| v.tag == tag).map(|(id, _)| *id).collect();
        for id in ids {
            self.stop(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::SoundFile;

    /// A 22050 Hz 8-bit mono WAV of `n` samples.
    pub fn wav(n: usize) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + n as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&22050u32.to_le_bytes());
        b.extend_from_slice(&22050u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&8u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(n as u32).to_le_bytes());
        b.extend((0..n).map(|i| if i % 20 < 10 { 0xc0 } else { 0x40 }));
        b
    }

    struct Fake;
    impl SampleSource for Fake {
        fn sound(&self, name: &str, _: bool) -> Option<SoundFile> {
            (key_of(name) != "MISSING").then(|| SoundFile { bytes: wav(22050), format: "wav", source_rate: Some(22050), klp: None })
        }
        fn module(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    /// A source whose WAV has a valid header and an empty data chunk (Shenandoah's SHENANDO.WAV).
    struct Empty;
    impl SampleSource for Empty {
        fn sound(&self, _: &str, _: bool) -> Option<SoundFile> {
            Some(SoundFile { bytes: wav(0), format: "wav", source_rate: Some(22050), klp: None })
        }
        fn module(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    #[test]
    fn a_zero_frame_sample_is_unplayable() {
        let mut a = Audio::mock(Box::new(Empty), Volumes::default());
        assert!(!a.has_sample("SHENANDO.WAV"));
        assert!(a.play("SHENANDO.WAV", &PlayOptions::looped(1.0)).is_none());
        assert!(a.play("SHENANDO.WAV", &PlayOptions::default()).is_none());
        let pcm = Pcm { rate: 22050, channels: 1, samples: Vec::new(), loop_from_frame: None };
        assert!(a.play_pcm(Arc::new(pcm), &PlayOptions::looped(1.0)).is_none());
    }

    #[test]
    fn plays_on_the_mock_backend_and_guards_one_shots() {
        let mut a = Audio::mock(Box::new(Fake), Volumes::default());
        assert!(a.has_output());
        let v = a.play("SKID-D1.wav", &PlayOptions::looped(1.0).at(Some([10.0, 0.0, 0.0]))).expect("a voice");
        assert!(a.playing(v));
        assert!(a.play("MISSING", &PlayOptions::default()).is_none());
        // A one-shot is not started twice at once.
        assert!(a.play("CRASH1", &PlayOptions::default()).is_some());
        assert!(a.play("CRASH1", &PlayOptions::default()).is_none());
        a.set_listener(Listener::default());
        a.set_echo(v, &[EchoTap { delay_s: 0.1, gain: 0.5 }]);
        a.set_rate(v, 1.2);
        a.process_mock(4);
        a.stop(v);
        assert!(!a.playing(v));
    }

    /// A sample with a KLP loop to its end, as the engine's (STARTIDL, M1-2-M2, ACCEL3B).
    struct Looped;
    impl SampleSource for Looped {
        fn sound(&self, _: &str, _: bool) -> Option<SoundFile> {
            Some(SoundFile { bytes: wav(18687), format: "wav", source_rate: Some(22050), klp: Some(omc_rules::sound_model::KlpLoop { start: 11828.0, end: None }) })
        }
        fn module(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
    }

    /// Loops go round for minutes on the backend, whatever their rate and start (they once stopped after one pass).
    #[test]
    fn loops_play_on() {
        let mut a = Audio::mock(Box::new(Looped), Volumes::default());
        let mut voices = Vec::new();
        for (k, rate) in [0.65, 1.0, 1.3, 1.6].into_iter().enumerate() {
            let o = PlayOptions { random_start: true, ..PlayOptions::looped(0.5) }.rate(rate).at(Some([30.0, 0.0, 0.0]));
            voices.push(a.play(&format!("L{k}"), &o).expect("a voice"));
        }
        let plain = a.play("PLAIN", &PlayOptions::looped(0.5)).expect("a voice");
        voices.push(plain);
        for step in 0..(120 * 60) {
            a.set_listener(Listener::default());
            for v in &voices {
                a.set_gain(*v, 0.5);
                a.set_rate(*v, 1.0 + 0.3 * ((step as f64) * 0.05).sin());
            }
            a.pump_mock(1.0 / 60.0);
            for v in &voices {
                assert!(a.playing(*v), "{v:?} stopped after {:.2} s: {}", step as f64 / 60.0, a.trace());
            }
        }
    }

    #[test]
    fn a_sample_is_decoded_once_and_named_by_stem() {
        let mut a = Audio::mock(Box::new(Fake), Volumes::default());
        assert!(a.has_sample("farm.wav"));
        assert!(a.has_sample("FARM"));
        assert_eq!(a.samples.len(), 1);
        assert_eq!(a.clip("FARM").unwrap().frames(), 22050);
    }

    #[test]
    fn panning_follows_the_listeners_facing() {
        let mut a = Audio::mock(Box::new(Fake), Volumes::default());
        // Facing game +z (north): game +x is to the right? The scene mirrors z, so facing +z in game is -z in the scene.
        a.listener = Listener { position: [0.0; 3], forward: [0.0, 0.0, 1.0], up: [0.0, 1.0, 0.0] };
        let east = a.pan_of(Some([10.0, 0.0, 0.0]));
        let west = a.pan_of(Some([-10.0, 0.0, 0.0]));
        assert!((east + west).abs() < 1e-9 && east.abs() > 0.99);
        assert_eq!(a.pan_of(Some([0.0, 0.0, 10.0])), 0.0);
    }

    #[test]
    fn tagged_voices_stop_together() {
        let mut a = Audio::mock(Box::new(Fake), Volumes::default());
        let race = a.play("A", &PlayOptions::looped(1.0).tag(1)).unwrap();
        let menu = a.play("B", &PlayOptions::looped(1.0)).unwrap();
        a.stop_tag(1);
        assert!(!a.playing(race));
        assert!(a.playing(menu));
    }

    #[test]
    fn a_loop_ending_past_the_sample_ends_at_it() {
        // M1-2-M2: 86547 frames, its KLP loop from 62811 to the end, given as 86548 / 22050 s.
        let r = loop_frames(Some((62811.0 / 22050.0, 86548.0 / 22050.0)), 22050, 86547);
        assert_eq!(r.frames(), (62811, 86547));
        assert_eq!(r.region().end, EndPosition::EndOfAudio);
        assert_eq!(loop_frames(None, 22050, 100).frames(), (0, 100));
        assert_eq!(loop_frames(Some((2.0, 1.0)), 10, 100).frames(), (0, 100));
        assert_eq!(loop_frames(Some((1.0, 5.0)), 10, 100).frames(), (10, 50));
    }

    #[test]
    fn decibels_of_amplitudes() {
        assert_eq!(decibels(0.0), Decibels::SILENCE);
        assert!((decibels(1.0).0).abs() < 1e-6);
        assert!((decibels(0.5).0 + 6.0206).abs() < 1e-3);
    }
}
