//! Playing the game's videos, ported from OpenMTM2 `src/ui/video-player.js` and the start and result videos of
//! `src/app/main.js` and `src/ui/screens/race.js` (lists from game/videos.js): a Smacker file decoded frame by frame by
//! OpenPhotex's reader, drawn over the whole window with its shape kept (omc-render `video`), its sound played through
//! the mixer and the picture kept in step with it. Any key, a click or a gamepad button ends it; Escape ends a run of
//! videos.
//!
//! The install's videos are read in place (`<install>\VIDEOS\...`, listed by `SYSTEM\EXTRAS.INI`), where the browser
//! reads the copy its setup made. The decoding runs on its own thread, which reads the sound first (all of it, as the
//! JS does) and then hands the frames over as the clock asks for them.

use omc_audio::engine::Audio;
use omc_audio::mixer::{Bus, Mixer, Pcm, PlayOptions, VoiceId};
use omc_render::video::VideoFrame;
use omc_render::Renderer;
use omc_rules::videos::{parse_video_lists, pick_video, race_video_key, video_path};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

/// How a video ended (video-player.js `playVideo`'s answer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoEnd {
    Ended,
    /// A key, a click or a button.
    Skipped,
    /// Escape: the rest of the run is not played.
    Stopped,
    /// The install lacks it or it cannot be read.
    Missing,
}

/// A decoded frame from the thread.
struct Decoded {
    pixels: Vec<u8>,
    palette: Vec<u8>,
}

enum Message {
    Sound(Option<Pcm>),
    Frame(Decoded),
    Failed,
}

/// The `[Video]` lists of the install's EXTRAS.INI and the video files it has (the asset worker's `videoLists`).
pub struct InstallVideos {
    folder: PathBuf,
    pub lists: BTreeMap<String, Vec<String>>,
}

impl InstallVideos {
    pub fn read(install: &Path) -> InstallVideos {
        let ini = omc_assets::install::find_case_insensitive(install, "SYSTEM/EXTRAS.INI")
            .or_else(|| omc_assets::install::find_case_insensitive(install, "EXTRAS.INI"))
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| b.iter().map(|&c| c as char).collect::<String>())
            .unwrap_or_default();
        InstallVideos { folder: install.to_path_buf(), lists: parse_video_lists(&ini) }
    }

    /// The file of a video path ("VIDEOS/WIN/WIN01.SMK"), when the install has it.
    pub fn file(&self, path: &str) -> Option<PathBuf> {
        omc_assets::install::find_case_insensitive(&self.folder, &video_path(path))
    }

    /// The start videos the install has (MSLogo, TRI, Open: `StartScene`).
    pub fn intro(&self) -> Vec<PathBuf> {
        self.lists.get("StartScene").map(|l| l.iter().filter_map(|p| self.file(p)).collect()).unwrap_or_default()
    }

    /// The video for the player's place among `count` trucks (`Win`, `Lose`, `Other`, the WCW ones after a Summit
    /// Rumble), one of its list at random.
    pub fn result(&self, place: usize, count: usize, summit: bool, random: f64) -> Option<PathBuf> {
        let key = race_video_key(place, count, summit);
        let mut r = Some(random);
        let pick = pick_video(&self.lists, &key, |p| self.file(p).is_some(), &mut || r.take().unwrap_or(0.0))?;
        self.file(&pick)
    }
}

/// One video playing.
pub struct VideoPlayer {
    rx: Receiver<Message>,
    width: u32,
    height: u32,
    tall: u32,
    frames: u32,
    frame_ms: f64,
    shown: i64,
    current: Option<Decoded>,
    sound: Option<Option<VoiceId>>,
    started: Option<Instant>,
    end: Option<VideoEnd>,
    pad_released: bool,
}

impl VideoPlayer {
    /// Opens the Smacker file at `path`; Err(Missing) when it cannot be read. `pad_down`: a gamepad button is held now
    /// (it must be let go before a press skips).
    pub fn open(path: &Path, pad_down: bool) -> Result<VideoPlayer, VideoEnd> {
        let bytes = std::fs::read(path).map_err(|_| VideoEnd::Missing)?;
        let info = openphotex::video::smk::smk_info(&bytes).map_err(|_| VideoEnd::Missing)?;
        let tall = if info.doubled || info.interlaced { 2 } else { 1 };
        let (tx, rx) = sync_channel(4);
        std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let Ok(mut d) = openphotex::video::smk::open_smk(&bytes) else {
                    let _ = tx.send(Message::Failed);
                    return;
                };
                // The sound, all of it, for its first track.
                let track = d.info.audio.first().copied();
                let mut pcm = track.map(|t| Pcm { rate: t.rate, channels: t.channels.clamp(1, 2) as u16, samples: Vec::new(), loop_from_frame: None });
                loop {
                    match d.next() {
                        Ok(Some(f)) => {
                            if let (Some(p), Some(t)) = (pcm.as_mut(), track) {
                                for a in f.audio.iter().filter(|a| a.track == t.track) {
                                    p.samples.extend_from_slice(&a.samples);
                                }
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            pcm = None;
                            break;
                        }
                    }
                }
                if tx.send(Message::Sound(pcm)).is_err() {
                    return;
                }
                d.rewind();
                loop {
                    match d.next() {
                        Ok(Some(f)) => {
                            if tx.send(Message::Frame(Decoded { pixels: f.pixels.to_vec(), palette: f.palette.to_vec() })).is_err() {
                                return;
                            }
                        }
                        Ok(None) => return,
                        Err(_) => {
                            let _ = tx.send(Message::Failed);
                            return;
                        }
                    }
                }
            })
            .map_err(|_| VideoEnd::Missing)?;
        Ok(VideoPlayer {
            rx,
            width: info.width,
            height: info.height,
            tall,
            frames: info.frames,
            frame_ms: info.frame_ms.max(1.0),
            shown: -1,
            current: None,
            sound: None,
            started: None,
            end: None,
            pad_released: !pad_down,
        })
    }

    /// A key went down (Escape stops the run), a click, or a gamepad's buttons: any skips.
    pub fn key(&mut self, escape: bool) {
        self.end.get_or_insert(if escape { VideoEnd::Stopped } else { VideoEnd::Skipped });
    }

    /// The gamepad this frame: a button pressed after all were let go skips.
    pub fn pad(&mut self, down: bool) {
        if !self.pad_released && !down {
            self.pad_released = true;
        } else if self.pad_released && down {
            self.key(false);
        }
    }

    /// One frame: the picture the clock asks for drawn; Some when the video is over.
    pub fn frame(&mut self, renderer: &mut Renderer, audio: &mut Audio) -> Option<VideoEnd> {
        if let Some(e) = self.end {
            return Some(self.close(renderer, audio, e));
        }
        // The sound first: the picture starts with it.
        if self.sound.is_none() {
            match self.rx.try_recv() {
                Ok(Message::Sound(pcm)) => {
                    // At the master's level times the effects', on the voice's channel (the JS's own gain to the output).
                    let voice = pcm.filter(|p| !p.samples.is_empty()).and_then(|p| audio.play_pcm(Arc::new(p), &PlayOptions::gain(1.0).bus(Bus::Commentary)));
                    self.sound = Some(voice);
                    self.started = Some(Instant::now());
                }
                Ok(_) | Err(std::sync::mpsc::TryRecvError::Disconnected) => return Some(self.close(renderer, audio, VideoEnd::Ended)),
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            }
        }
        let now = match self.sound.flatten().and_then(|v| audio.position(v)) {
            Some(p) => p,
            None => self.started.map(|s| s.elapsed().as_secs_f64()).unwrap_or(0.0),
        };
        let want = ((now * 1000.0) / self.frame_ms).floor() as i64;
        while self.shown < want && self.shown < self.frames as i64 - 1 {
            match self.rx.recv() {
                Ok(Message::Frame(f)) => {
                    self.current = Some(f);
                    self.shown += 1;
                }
                _ => return Some(self.close(renderer, audio, VideoEnd::Ended)),
            }
        }
        if let Some(f) = &self.current {
            renderer.render_video(&VideoFrame { width: self.width, height: self.height, tall: self.tall, pixels: &f.pixels, palette: &f.palette });
        }
        if self.shown >= self.frames as i64 - 1 && want >= self.frames as i64 {
            return Some(self.close(renderer, audio, VideoEnd::Ended));
        }
        None
    }

    fn close(&mut self, renderer: &mut Renderer, audio: &mut Audio, e: VideoEnd) -> VideoEnd {
        if let Some(Some(v)) = self.sound {
            audio.stop(v);
        }
        renderer.end_video();
        e
    }
}

/// A run of videos (`playVideos`): one after another; Escape ends the run.
pub struct VideoRun {
    paths: Vec<PathBuf>,
    playing: Option<VideoPlayer>,
}

impl VideoRun {
    pub fn new(paths: Vec<PathBuf>) -> VideoRun {
        VideoRun { paths: paths.into_iter().rev().collect(), playing: None }
    }

    pub fn key(&mut self, escape: bool) {
        if let Some(p) = self.playing.as_mut() {
            p.key(escape);
        }
    }

    pub fn pad(&mut self, down: bool) {
        if let Some(p) = self.playing.as_mut() {
            p.pad(down);
        }
    }

    /// Ends the run at once, its picture and its sound, without drawing (the headset's menus show no start videos).
    pub fn stop(&mut self, renderer: &mut Renderer, audio: &mut Audio) {
        self.paths.clear();
        if let Some(mut p) = self.playing.take() {
            p.key(true);
            p.frame(renderer, audio);
        }
    }

    /// One frame; true while the run plays.
    pub fn frame(&mut self, renderer: &mut Renderer, audio: &mut Audio, pad_down: bool) -> bool {
        loop {
            if self.playing.is_none() {
                let Some(next) = self.paths.pop() else { return false };
                match VideoPlayer::open(&next, pad_down) {
                    Ok(p) => self.playing = Some(p),
                    Err(_) => {
                        eprintln!("Video {}: not a Smacker file OpenPhotex reads", next.display());
                        continue;
                    }
                }
            }
            let p = self.playing.as_mut().expect("opened");
            match p.frame(renderer, audio) {
                None => return true,
                Some(VideoEnd::Stopped) => {
                    self.playing = None;
                    self.paths.clear();
                    return false;
                }
                Some(_) => self.playing = None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installs_lists_and_files() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let install = PathBuf::from(home).join("games/mtm2");
        if !install.join("SYSTEM").exists() {
            return;
        }
        let v = InstallVideos::read(&install);
        // Every start video the install has is a Smacker file the reader opens.
        for p in v.intro() {
            let bytes = std::fs::read(&p).unwrap();
            assert!(openphotex::video::smk::smk_info(&bytes).is_ok(), "{}", p.display());
        }
    }
}
