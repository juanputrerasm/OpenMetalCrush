//! What the sound's users ask of the mixer: the interface of OpenMTM2's `src/audio/audio-engine.js` (`play`, the voice's
//! `setGain`, `setRate`, `setPosition`, `setEcho`, `stop`, `playBuffer`, `playMod`, `sample`, `preload`, `setDucking`
//! and the race's `scoped().stopAll()`), as a trait so the truck, world, commentary and jukebox players run against the
//! real mixer (`crate::engine::Audio`) or a recording stand-in in tests (`testing::RecordingMixer`).
//!
//! The JavaScript's voices are promises because the browser decodes a sample on its first use; here a sample is
//! decoded on the spot (MTM2's are small PCM WAVs) so `play` answers at once.

use omc_rules::sound_model::{EchoTap, KlpLoop};
use std::sync::Arc;

/// The mixer's channels: the effects (compressed, ducked under the announcer), the music and the announcer's voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Bus {
    #[default]
    Effects,
    Music,
    Commentary,
}

/// A voice's handle. Never reused while the mixer lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VoiceId(pub u64);

/// Who started a voice, so all of one user's voices stop together (`scoped().stopAll()`): 0 for none.
pub type Tag = u16;
/// The race's voices (ui/screens/race.js's scoped mixer).
pub const TAG_RACE: Tag = 1;
/// A replay's voices (ui/screens/replay.js's scoped mixer).
pub const TAG_REPLAY: Tag = 2;

/// `play`'s options (audio-engine.js `play`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayOptions {
    pub gain: f64,
    pub rate: f64,
    /// Loop, at the sample's `.KLP` loop points.
    pub looped: bool,
    /// Game feet; None for unpositioned (the player's own truck, the music, the voice).
    pub position: Option<[f64; 3]>,
    pub bus: Bus,
    /// Start a loop at a random place inside its loop, as the game starts its engine samples.
    pub random_start: bool,
    /// A positioned voice heard further into the range, 1..2 (a Community Patch 4 waterfall's).
    pub hearing: f64,
    pub echo: Vec<EchoTap>,
    /// Seconds into the sound (`playBuffer`'s `offset`).
    pub offset_s: f64,
    pub tag: Tag,
}

impl Default for PlayOptions {
    fn default() -> Self {
        PlayOptions { gain: 1.0, rate: 1.0, looped: false, position: None, bus: Bus::Effects, random_start: false, hearing: 1.0, echo: Vec::new(), offset_s: 0.0, tag: 0 }
    }
}

impl PlayOptions {
    pub fn gain(gain: f64) -> Self {
        PlayOptions { gain, ..Default::default() }
    }
    pub fn looped(gain: f64) -> Self {
        PlayOptions { gain, looped: true, ..Default::default() }
    }
    pub fn at(mut self, position: Option<[f64; 3]>) -> Self {
        self.position = position;
        self
    }
    pub fn rate(mut self, rate: f64) -> Self {
        self.rate = rate;
        self
    }
    pub fn bus(mut self, bus: Bus) -> Self {
        self.bus = bus;
        self
    }
    pub fn echo(mut self, echo: &[EchoTap]) -> Self {
        self.echo = echo.to_vec();
        self
    }
    pub fn tag(mut self, tag: Tag) -> Self {
        self.tag = tag;
        self
    }
}

/// PCM made here: the announcer's phrase, a video's sound track, a rendered tracker module. Interleaved `channels`
/// (1 or 2) samples at `rate`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
    /// Loop back to this frame at the end (a module's loop point), or None to play once.
    pub loop_from_frame: Option<usize>,
}

impl Pcm {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }
    pub fn duration(&self) -> f64 {
        if self.rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.rate as f64
        }
    }
}

/// A sound file as the install has it (worker/sound-file.js `findSound` and the asset worker's `sound`): its bytes, its
/// format ("wav", "ogg", "mp3"), the rate it was made at and its `.KLP` loop.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundFile {
    pub bytes: Vec<u8>,
    pub format: &'static str,
    pub source_rate: Option<u32>,
    pub klp: Option<KlpLoop>,
}

/// Where the mixer reads sounds from (the mounted install).
pub trait SampleSource {
    /// `SOUND\<stem>.OGG`, `.MP3` or `.WAV` for a name as the game writes it; with `only_wav` the game's WAV alone.
    fn sound(&self, name: &str, only_wav: bool) -> Option<SoundFile>;
    /// A tracker module's bytes (`MUSIC\<stem>.MOD`, else `SOUND\<stem>.MOD`).
    fn module(&self, name: &str) -> Option<Vec<u8>>;
}

/// No sounds at all.
pub struct NoSamples;

impl SampleSource for NoSamples {
    fn sound(&self, _: &str, _: bool) -> Option<SoundFile> {
        None
    }
    fn module(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}

/// The mixer as its users see it.
pub trait Mixer {
    /// Start a sample by name; None when the install lacks it or the one-shot guard holds it back.
    fn play(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId>;
    /// Play PCM made here (`playBuffer`); loops at its `loop_from_frame` when `o.looped`.
    fn play_pcm(&mut self, pcm: Arc<Pcm>, o: &PlayOptions) -> Option<VoiceId>;
    /// A tracker module's rendered PCM looped (`playMod`).
    fn play_mod(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId>;
    /// A sample's decoded PCM, for joining clips (the announcer); None when the install lacks it.
    fn clip(&mut self, name: &str) -> Option<Arc<Pcm>>;
    /// Whether the install has a sample (`sample(name)` resolving to data).
    fn has_sample(&mut self, name: &str) -> bool;
    fn set_gain(&mut self, v: VoiceId, gain: f64);
    fn set_rate(&mut self, v: VoiceId, rate: f64);
    fn set_position(&mut self, v: VoiceId, p: [f64; 3]);
    fn set_echo(&mut self, v: VoiceId, echo: &[EchoTap]);
    fn stop(&mut self, v: VoiceId);
    /// Whether a voice still sounds (not stopped, not at its end).
    fn playing(&self, v: VoiceId) -> bool;
    /// Where a voice is, seconds into its sound.
    fn position(&self, v: VoiceId) -> Option<f64>;
    /// How long a voice's sound is, seconds (the jukebox's piece).
    fn duration(&self, v: VoiceId) -> Option<f64>;
    /// A tracker module rendered to PCM, with its loop point (the jukebox plays it once).
    fn module_pcm(&mut self, name: &str) -> Option<Arc<Pcm>>;
    /// Load samples ahead of their first use.
    fn preload(&mut self, names: &[&str]);
    /// The announcer speaks: the effects and the music go down under it.
    fn set_ducking(&mut self, on: bool);
    /// Stop every voice started with `tag` (`scoped().stopAll()`).
    fn stop_tag(&mut self, tag: Tag);
}

/// A mixer that records what it is asked, for tests: every voice plays until stopped or `end`ed.
pub mod testing {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// One `play` as asked.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Played {
        pub id: VoiceId,
        pub name: String,
        pub options: PlayOptions,
    }

    #[derive(Debug, Default)]
    pub struct RecordingMixer {
        pub plays: Vec<Played>,
        pub live: BTreeSet<VoiceId>,
        pub gains: BTreeMap<VoiceId, f64>,
        pub rates: BTreeMap<VoiceId, f64>,
        pub positions: BTreeMap<VoiceId, [f64; 3]>,
        pub echoes: BTreeMap<VoiceId, Vec<EchoTap>>,
        pub ducked: bool,
        /// Names the install lacks (`play` answers None for them).
        pub missing: BTreeSet<String>,
        /// The PCM clips `clip` answers, by upper-case name; others get a 0.1 s mono clip at 22050 Hz.
        pub clips: BTreeMap<String, Arc<Pcm>>,
        next: u64,
    }

    impl RecordingMixer {
        pub fn new() -> Self {
            RecordingMixer::default()
        }
        /// The voice reaches its end, as a one-shot does.
        pub fn end(&mut self, v: VoiceId) {
            self.live.remove(&v);
        }
        pub fn names(&self) -> Vec<String> {
            self.plays.iter().map(|p| p.name.clone()).collect()
        }
        fn lacks(&self, name: &str) -> bool {
            self.missing.contains(&name.to_ascii_uppercase())
        }
        fn start(&mut self, name: &str, o: &PlayOptions) -> VoiceId {
            self.next += 1;
            let id = VoiceId(self.next);
            self.plays.push(Played { id, name: name.to_string(), options: o.clone() });
            self.live.insert(id);
            id
        }
    }

    impl Mixer for RecordingMixer {
        fn play(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId> {
            if self.lacks(name) {
                return None;
            }
            Some(self.start(name, o))
        }
        fn play_pcm(&mut self, _pcm: Arc<Pcm>, o: &PlayOptions) -> Option<VoiceId> {
            Some(self.start("<pcm>", o))
        }
        fn play_mod(&mut self, name: &str, o: &PlayOptions) -> Option<VoiceId> {
            if self.lacks(name) {
                return None;
            }
            Some(self.start(name, o))
        }
        fn clip(&mut self, name: &str) -> Option<Arc<Pcm>> {
            if self.lacks(name) {
                return None;
            }
            let key = name.to_ascii_uppercase();
            Some(self.clips.get(&key).cloned().unwrap_or_else(|| Arc::new(Pcm { rate: 22050, channels: 1, samples: vec![0.0; 2205], loop_from_frame: None })))
        }
        fn has_sample(&mut self, name: &str) -> bool {
            !self.lacks(name)
        }
        fn set_gain(&mut self, v: VoiceId, gain: f64) {
            self.gains.insert(v, gain);
        }
        fn set_rate(&mut self, v: VoiceId, rate: f64) {
            self.rates.insert(v, rate);
        }
        fn set_position(&mut self, v: VoiceId, p: [f64; 3]) {
            self.positions.insert(v, p);
        }
        fn set_echo(&mut self, v: VoiceId, echo: &[EchoTap]) {
            self.echoes.insert(v, echo.to_vec());
        }
        fn stop(&mut self, v: VoiceId) {
            self.live.remove(&v);
        }
        fn playing(&self, v: VoiceId) -> bool {
            self.live.contains(&v)
        }
        fn position(&self, v: VoiceId) -> Option<f64> {
            self.live.contains(&v).then_some(0.0)
        }
        fn duration(&self, v: VoiceId) -> Option<f64> {
            self.live.contains(&v).then_some(1.0)
        }
        fn module_pcm(&mut self, name: &str) -> Option<Arc<Pcm>> {
            if self.lacks(name) {
                return None;
            }
            Some(Arc::new(Pcm { rate: 44100, channels: 2, samples: vec![0.0; 882], loop_from_frame: Some(0) }))
        }
        fn preload(&mut self, _: &[&str]) {}
        fn set_ducking(&mut self, on: bool) {
            self.ducked = on;
        }
        fn stop_tag(&mut self, tag: Tag) {
            let ids: Vec<VoiceId> = self.plays.iter().filter(|p| p.options.tag == tag).map(|p| p.id).collect();
            for id in ids {
                self.live.remove(&id);
            }
        }
    }
}
