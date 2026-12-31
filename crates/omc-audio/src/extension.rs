//! The sounds imported mutators make for a race's trucks (their `effects`), ported from OpenMTM2
//! `src/audio/extension-audio.js`: loops, each kept for as long as the script asks for it, and sounds played once. The
//! player's truck is heard unpositioned, the others where they are, and none past `AUDIBLE_FT`, as their own sounds are
//! (`truck`).

use crate::mixer::{Mixer, PlayOptions, Tag, VoiceId};
use crate::truck::AUDIBLE_FT;

/// A sound a script asks for: its name, volume and rate.
pub type Asked<'a> = (&'a str, f64, f64);

pub struct ExtensionAudio {
    /// Each truck's loops by name; no voice for one the install cannot play.
    loops: Vec<Vec<(String, Option<VoiceId>)>>,
    player: usize,
    tag: Tag,
    muted: bool,
}

fn stop(m: &mut dyn Mixer, voice: Option<VoiceId>) {
    if let Some(v) = voice {
        m.stop(v);
    }
}

impl ExtensionAudio {
    pub fn new(count: usize, player: usize, tag: Tag) -> ExtensionAudio {
        ExtensionAudio { loops: vec![Vec::new(); count], player, tag, muted: false }
    }

    /// What truck `i`'s scripts ask for now, `pos` where it is heard, feet.
    pub fn take<'a>(&mut self, m: &mut dyn Mixer, i: usize, loops: impl Iterator<Item = Asked<'a>>, shots: impl Iterator<Item = Asked<'a>>, pos: [f64; 3], listener: [f64; 3]) {
        let near = i == self.player || (pos[0] - listener[0]).hypot(pos[2] - listener[2]) < AUDIBLE_FT;
        let Some(mine) = self.loops.get_mut(i).filter(|_| !self.muted) else { return };
        let asked: Vec<Asked> = loops.filter(|_| near).collect();
        mine.retain(|(name, voice)| {
            let kept = asked.iter().any(|a| a.0 == name);
            if !kept {
                stop(m, *voice);
            }
            kept
        });
        let at = (i != self.player).then_some(pos);
        for (name, gain, rate) in asked {
            match mine.iter().find(|(n, _)| n == name) {
                Some((_, Some(v))) => {
                    m.set_gain(*v, gain);
                    m.set_rate(*v, rate);
                }
                Some(_) => {}
                None => {
                    let voice = m.play(name, &PlayOptions::looped(gain).rate(rate).at(at).tag(self.tag));
                    mine.push((name.to_string(), voice));
                }
            }
        }
        for (name, gain, rate) in shots.filter(|_| near) {
            m.play(name, &PlayOptions::gain(gain).rate(rate).at(at).tag(self.tag));
        }
    }

    /// Once a frame: truck `i`'s loops go with it.
    pub fn follow(&self, m: &mut dyn Mixer, i: usize, pos: [f64; 3]) {
        if i != self.player {
            for v in self.loops.get(i).into_iter().flatten().filter_map(|l| l.1) {
                m.set_position(v, pos);
            }
        }
    }

    pub fn set_muted(&mut self, m: &mut dyn Mixer, on: bool) {
        self.muted = on;
        if on {
            self.dispose(m);
        }
    }

    pub fn dispose(&mut self, m: &mut dyn Mixer) {
        for (_, voice) in self.loops.iter_mut().flat_map(|l| l.drain(..)) {
            stop(m, voice);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::testing::RecordingMixer;
    use crate::mixer::TAG_RACE;

    #[test]
    fn a_loop_lasts_as_long_as_it_is_asked_for_and_is_not_heard_from_afar() {
        let (mut m, mut a) = (RecordingMixer::new(), ExtensionAudio::new(2, 0, TAG_RACE));
        let none = || std::iter::empty();
        for gain in [0.5, 0.75] {
            a.take(&mut m, 0, [("EXT:x:low", gain, 1.0)].into_iter(), [("EXT:x:bang", 1.0, 1.0)].into_iter(), [5000.0; 3], [0.0; 3]);
        }
        assert_eq!(m.names(), ["EXT:x:low", "EXT:x:bang", "EXT:x:bang"]);
        assert_eq!((m.plays[0].options.position, m.gains[&m.plays[0].id]), (None, 0.75));
        a.take(&mut m, 0, none(), none(), [0.0; 3], [0.0; 3]);
        assert!(!m.live.contains(&m.plays[0].id));
        a.take(&mut m, 1, [("EXT:x:low", 1.0, 1.0)].into_iter(), none(), [100.0, 0.0, 0.0], [0.0; 3]);
        let far = m.plays[3].id;
        a.follow(&mut m, 1, [200.0, 0.0, 0.0]);
        assert_eq!(m.positions[&far], [200.0, 0.0, 0.0]);
        a.take(&mut m, 1, [("EXT:x:low", 1.0, 1.0)].into_iter(), none(), [1000.0, 0.0, 0.0], [0.0; 3]);
        assert!(!m.live.contains(&far));
    }
}
