//! Speaking a phrase, ported from OpenMTM2 `src/audio/commentary-audio.js` (MONSTER_EXE_ANALYSIS.md 12, "Commentary
//! (Trucksfx.c)", 0x421600): its clips are read and joined end to end into one sound, as the game builds one buffer,
//! and played once on the commentary bus at 0.7, the rest of the mix ducked under it. Driver names come from each
//! truck's own name clips. A clip the install lacks is left out, so a phrase still comes out; a phrase whose clips are
//! all missing is not said. With `whole` (CP3's announcer) a phrase missing any clip is not said at all.
//!
//! `RaceCommentary` is the race screen's part (OpenMTM2 `src/ui/screens/race.js`, `sayPhrase` and `commentaryFrame`):
//! the watcher's triggers into the queue, the start and GO said at once, the queue's phrase said, as a voice and as a
//! line of text, each when switched on.

use crate::mixer::{Bus, Mixer, Pcm, PlayOptions, VoiceId};
use omc_rules::commentary::{commentary_tables, number_clip, parse_spec, phrase_text, text_seconds, CommentaryQueue, CommentaryTables, Picked, PhraseCtx, PhrasePicker, Rand, Token, COMMENTARY_GAIN};
use omc_rules::commentary_events::{CommentaryWatcher, WatchFrame, WatcherOptions};
use std::sync::Arc;

/// The clip names of a phrase for `drivers` (each truck's three name wave files, in entrant order); None where a
/// driver or number has no clip (`phraseClips`).
pub fn phrase_clips(phrase: &Picked, drivers: &[Vec<String>]) -> Vec<Option<String>> {
    parse_spec(phrase.script)
        .into_iter()
        .map(|t| match t {
            Token::Wav(name) => Some(name),
            Token::Number { arg } => phrase.numbers.iter().find(|(a, _)| *a == arg).and_then(|(_, n)| number_clip(*n)).map(String::from),
            Token::Name { variant, arg } => {
                let driver = phrase.args.get(arg.wrapping_sub(1)).and_then(|&d| drivers.get(d.wrapping_sub(1)));
                driver.and_then(|w| omc_rules::commentary::name_clip(w, variant)).map(String::from)
            }
        })
        .collect()
}

/// One channel of a clip at `rate`, linearly resampled when the clip was made at another.
fn channel_at(clip: &Pcm, c: usize, rate: u32) -> Vec<f32> {
    let ch = clip.channels.max(1) as usize;
    let c = c.min(ch - 1);
    let src: Vec<f32> = clip.samples.iter().skip(c).step_by(ch).copied().collect();
    if clip.rate == rate || clip.rate == 0 || src.is_empty() {
        return src;
    }
    let n = ((src.len() as f64) * rate as f64 / clip.rate as f64).round() as usize;
    let k = clip.rate as f64 / rate as f64;
    (0..n)
        .map(|i| {
            let x = i as f64 * k;
            let a = x.floor() as usize;
            let f = (x - a as f64) as f32;
            let s0 = src[a.min(src.len() - 1)];
            let s1 = src[(a + 1).min(src.len() - 1)];
            s0 + (s1 - s0) * f
        })
        .collect()
}

/// Join decoded clips into one sound at the first clip's rate; mono clips feed every channel (`joinClips`). None when
/// there is no clip.
pub fn join_clips(clips: &[Option<Arc<Pcm>>]) -> Option<Pcm> {
    let list: Vec<&Arc<Pcm>> = clips.iter().flatten().collect();
    let first = list.first()?;
    let rate = first.rate;
    let channels = list.iter().map(|p| p.channels.max(1)).max().unwrap_or(1);
    let parts: Vec<Vec<Vec<f32>>> = list.iter().map(|p| (0..channels as usize).map(|c| channel_at(p, c, rate)).collect()).collect();
    let frames: usize = parts.iter().map(|p| p[0].len()).sum();
    let mut samples = Vec::with_capacity(frames * channels as usize);
    for part in &parts {
        for i in 0..part[0].len() {
            for ch in part {
                samples.push(ch.get(i).copied().unwrap_or(0.0));
            }
        }
    }
    Some(Pcm { rate, channels, samples, loop_from_frame: None })
}

/// The announcer's voice (`createCommentaryAudio`).
pub struct CommentaryAudio {
    /// Each driver's three name clips, in entrant order.
    drivers: Vec<Vec<String>>,
    gain: f64,
    whole: bool,
    current: Option<VoiceId>,
    disposed: bool,
}

impl CommentaryAudio {
    pub fn new(drivers: Vec<Vec<String>>, whole: bool) -> CommentaryAudio {
        CommentaryAudio { drivers, gain: COMMENTARY_GAIN, whole, current: None, disposed: false }
    }

    /// Whether a phrase is being said (the game's 0x464450): the queue keeps quiet meanwhile.
    pub fn speaking(&self, mixer: &dyn Mixer) -> bool {
        self.current.is_some_and(|v| mixer.playing(v))
    }

    /// Say a phrase; false when it could not be (already speaking, no clips, a CP3 phrase missing one).
    pub fn speak(&mut self, mixer: &mut dyn Mixer, phrase: &Picked) -> bool {
        self.update(mixer);
        if self.disposed || self.current.is_some() {
            return false;
        }
        let clips = phrase_clips(phrase, &self.drivers);
        if self.whole && clips.iter().any(Option::is_none) {
            return false;
        }
        let decoded: Vec<Option<Arc<Pcm>>> = clips.iter().flatten().map(|n| mixer.clip(n)).collect();
        if self.whole && decoded.iter().any(Option::is_none) {
            return false;
        }
        let Some(joined) = join_clips(&decoded) else { return false };
        mixer.set_ducking(true);
        self.current = mixer.play_pcm(Arc::new(joined), &PlayOptions::gain(self.gain).bus(Bus::Commentary));
        if self.current.is_none() {
            mixer.set_ducking(false);
        }
        self.current.is_some()
    }

    /// Once a frame: a phrase that has ended lets the mix back up.
    pub fn update(&mut self, mixer: &mut dyn Mixer) {
        if let Some(v) = self.current {
            if !mixer.playing(v) {
                self.current = None;
                if !self.disposed {
                    mixer.set_ducking(false);
                }
            }
        }
    }

    pub fn dispose(&mut self, mixer: &mut dyn Mixer) {
        self.disposed = true;
        if let Some(v) = self.current.take() {
            mixer.stop(v);
        }
        mixer.set_ducking(false);
    }
}

/// An entrant as the announcer names it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CommentaryDriver {
    /// The driver's name (the port's default in the text).
    pub name: String,
    /// The truck's name (the game's, with "commentary truck names").
    pub truck: String,
    /// The truck's three name clips (its .TRK "Wave File" names).
    pub waves: Vec<String>,
}

/// What a race's announcer is told at the start (ui/screens/race.js).
#[derive(Debug, Clone, Default)]
pub struct RaceCommentaryOptions {
    /// The entrants in race order, the player first.
    pub drivers: Vec<CommentaryDriver>,
    /// Settings: `commentary` (the voice), `textCommentary` (the line), `cp3Commentary`, `commentaryTruckNames`.
    pub voice: bool,
    pub text: bool,
    pub cp3: bool,
    pub truck_names: bool,
    /// The watcher's options (summit, drag, the track's SIT, a weekend, the boxes' models and types); its `cp3` is set
    /// from `cp3` above.
    pub watcher: WatcherOptions,
}

/// A line of the announcer's to show, and for how long (`textSeconds`).
#[derive(Debug, Clone, PartialEq)]
pub struct CommentaryLine {
    pub text: String,
    pub seconds: f64,
}

fn xorshift(mut s: u64) -> Rand {
    if s == 0 {
        s = 0x9e37_79b9_7f4a_7c15;
    }
    Box::new(move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// The race's announcer: watcher, queue, phrase picker and voice.
pub struct RaceCommentary {
    o: RaceCommentaryOptions,
    tables: CommentaryTables,
    watcher: CommentaryWatcher,
    queue: CommentaryQueue,
    picker: PhrasePicker,
    audio: CommentaryAudio,
}

impl RaceCommentary {
    pub fn new(mut o: RaceCommentaryOptions, seed: u64) -> RaceCommentary {
        o.watcher.cp3 = o.cp3;
        let tables = commentary_tables(o.cp3);
        let summit = o.watcher.summit;
        let watcher = CommentaryWatcher::new(o.watcher.clone(), xorshift(seed ^ 0x51));
        let queue = CommentaryQueue::new(summit, &tables);
        let picker = PhrasePicker::new(xorshift(seed), &tables);
        // CP3's drag calls need its own Sound.POD: a phrase missing a clip is shown, not half said.
        let audio = CommentaryAudio::new(o.drivers.iter().map(|d| d.waves.clone()).collect(), o.cp3);
        RaceCommentary { o, tables, watcher, queue, picker, audio }
    }

    /// Whether the announcer is speaking.
    pub fn speaking(&self, mixer: &dyn Mixer) -> bool {
        self.audio.speaking(mixer)
    }

    /// Say a trigger's phrase now: its voice and its line, each when switched on (`sayPhrase`).
    fn say(&mut self, mixer: &mut dyn Mixer, group: &str, args: &[usize], ctx: &PhraseCtx) -> Option<CommentaryLine> {
        let phrase = self.picker.pick(group, args, ctx)?;
        if self.o.voice {
            self.audio.speak(mixer, &phrase);
        }
        let mut names: Vec<String> = phrase
            .args
            .iter()
            .map(|&n| self.o.drivers.get(n.wrapping_sub(1)).map(|d| if self.o.truck_names { d.truck.clone() } else { d.name.clone() }).unwrap_or_default())
            .collect();
        for (arg, value) in &phrase.numbers {
            if *arg >= 1 {
                if names.len() < *arg {
                    names.resize(*arg, String::new());
                }
                names[arg - 1] = value.to_string();
            }
        }
        let line = if phrase.text.is_empty() { String::new() } else { phrase_text(phrase.text, &names) };
        (self.o.text && !line.is_empty()).then(|| CommentaryLine { seconds: text_seconds(&line), text: line })
    }

    /// One frame (`commentaryFrame`, with the watcher's update before it): call while the race runs, not paused and
    /// not finishing. Returns the first line said this frame, for the caption, when the text is on.
    pub fn frame(&mut self, mixer: &mut dyn Mixer, frame: &WatchFrame, dt: f64) -> Option<CommentaryLine> {
        self.audio.update(mixer);
        let triggers = self.watcher.update(frame);
        if !self.o.voice && !self.o.text {
            return None;
        }
        let mut shown = None;
        for t in triggers {
            if self.tables.groups.get(t.group).is_some_and(|g| g.now) {
                if !self.audio.speaking(mixer) {
                    let line = self.say(mixer, t.group, &t.args, &t.ctx);
                    shown = shown.or(line);
                }
            } else {
                self.queue.add(t.group, t.args, t.ctx);
            }
        }
        let speaking = self.audio.speaking(mixer);
        if let Some(next) = self.queue.tick(dt, speaking) {
            let line = self.say(mixer, next.group, &next.args, &next.ctx);
            shown = shown.or(line);
        }
        shown
    }

    /// The race ends: the voice stops and the mix comes back up.
    pub fn dispose(&mut self, mixer: &mut dyn Mixer) {
        self.audio.dispose(mixer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;
    use omc_rules::commentary_events::{WatchRace, WatchRaceTruck, WatchSound, WatchTruck};

    fn picked(script: &'static str, args: Vec<usize>) -> Picked {
        Picked { script, text: "", args, numbers: vec![] }
    }
    fn waves(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    fn pcm(values: &[f32], channels: u16) -> Option<Arc<Pcm>> {
        Some(Arc::new(Pcm { rate: 22050, channels, samples: values.to_vec(), loop_from_frame: None }))
    }

    #[test]
    fn names_from_each_trucks_wave_files() {
        let drivers = vec![waves(&["af.wav", "au.wav", "ad.wav"]), waves(&["bf.wav", "bu.wav", "bd.wav"])];
        let clips = phrase_clips(&picked("(<<1>> pass_13.wav )<<2>>", vec![2, 1]), &drivers);
        assert_eq!(clips, [Some("bu.wav".into()), Some("pass_13.wav".into()), Some("ad.wav".into())]);
    }

    #[test]
    fn numbers_are_said_with_cp3s_clips() {
        let p = Picked { script: "(<<1>> STAGE5.WAV <<2>> SECONDS.WAV STAGE6.WAV", text: "", args: vec![1], numbers: vec![(2, 20)] };
        let clips: Vec<String> = phrase_clips(&p, &[waves(&["bf1", "bf2", "bf3"])]).into_iter().flatten().collect();
        assert_eq!(clips, ["bf2", "STAGE5.WAV", "TWENTY.WAV", "SECONDS.WAV", "STAGE6.WAV"]);
    }

    #[test]
    fn clips_join_end_to_end() {
        // A mono clip of [1, 2], none, and a stereo one of frames (3,3) (4,4) (5,5).
        let joined = join_clips(&[pcm(&[1.0, 2.0], 1), None, pcm(&[3.0, 3.0, 4.0, 4.0, 5.0, 5.0], 2)]).unwrap();
        assert_eq!(joined.channels, 2);
        let left: Vec<f32> = joined.samples.iter().step_by(2).copied().collect();
        let right: Vec<f32> = joined.samples.iter().skip(1).step_by(2).copied().collect();
        assert_eq!(left, [1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(right, [1.0, 2.0, 3.0, 4.0, 5.0], "a mono clip feeds both channels");
        assert_eq!(join_clips(&[None]), None);
        // Another rate is brought to the first's.
        let other = Some(Arc::new(Pcm { rate: 11025, channels: 1, samples: vec![0.0; 100], loop_from_frame: None }));
        assert_eq!(join_clips(&[pcm(&[0.0; 10], 1), other]).unwrap().frames(), 210);
    }

    #[test]
    fn a_phrase_is_one_sound_at_0_7_the_race_ducked() {
        let mut m = RecordingMixer::new();
        m.missing.insert("MISSING.WAV".into());
        let mut c = CommentaryAudio::new(vec![], false);
        assert!(c.speak(&mut m, &picked("ready.wav missing.wav go.wav", vec![])));
        assert!(c.speaking(&m));
        assert!(m.ducked);
        let p = m.plays.last().unwrap();
        assert_eq!((p.options.gain, p.options.bus), (0.7, Bus::Commentary));
        let id = p.id;
        m.end(id);
        c.update(&mut m);
        assert!(!c.speaking(&m));
        assert!(!m.ducked);
    }

    #[test]
    fn cp3_leaves_out_a_phrase_missing_a_clip() {
        let mut m = RecordingMixer::new();
        m.missing.insert("STAGE3.WAV".into());
        let drivers = vec![waves(&["a", "b", "c"])];
        assert!(!CommentaryAudio::new(drivers.clone(), true).speak(&mut m, &picked("(<<1>> STAGE3.WAV", vec![1])));
        assert!(m.plays.is_empty());
        assert!(CommentaryAudio::new(drivers, false).speak(&mut m, &picked("(<<1>> STAGE3.WAV", vec![1])));
        assert_eq!(m.plays.len(), 1);
    }

    fn frame(now: f64) -> WatchFrame {
        let truck = || Some(WatchTruck { pos: [0.0; 3], up: 1.0, forward_y: 0.0, sound: WatchSound { speed: 40.0, ..Default::default() } });
        WatchFrame {
            now,
            watched: Some(0),
            checkpoints: 8,
            lamps: vec![2, 2],
            race: Some(WatchRace { started: now >= 3.0, laps: 3, trucks: vec![Some(WatchRaceTruck { place: Some(1), ..Default::default() }), Some(WatchRaceTruck { place: Some(2), ..Default::default() })], ..Default::default() }),
            trucks: vec![truck(), truck()],
            ..Default::default()
        }
    }

    #[test]
    fn the_race_says_its_start_and_shows_the_line() {
        let mut m = RecordingMixer::new();
        let drivers = vec![CommentaryDriver { name: "Mark".into(), truck: "Bigfoot".into(), waves: waves(&["a", "b", "c"]) }; 2];
        let mut rc = RaceCommentary::new(RaceCommentaryOptions { drivers, voice: true, text: true, ..Default::default() }, 1);
        let line = rc.frame(&mut m, &frame(0.5), 1.0 / 60.0);
        assert!(line.is_some_and(|l| !l.text.is_empty() && l.seconds > 1.0));
        assert_eq!(m.plays.len(), 1, "the intro is said at once");
        assert!(rc.speaking(&m));
        // GO comes while the intro still plays: not said over it.
        rc.frame(&mut m, &frame(3.1), 1.0 / 60.0);
        assert_eq!(m.plays.len(), 1);
        rc.dispose(&mut m);
        assert!(!m.ducked);
    }
}
