//! Ports `src/audio/mod.ts`: ProTracker modules (`.MOD`), the music MTM2 plays through its built-in
//! "%u-channel MOD" player (MONSTER.EXE 0x5580f0): `MUSIC\SEX.MOD` in SOUND.POD is a 6-channel one.
//!
//! `parse_mod` reads the file; `render_mod` plays it into a stereo buffer, offline, once through to where the song
//! loops back on itself. The player follows ProTracker 2 as far as the effects go: arpeggio, slides, tone
//! portamento, vibrato, tremolo, sample offset, volume slides, position jump, pattern break, set volume, speed and
//! tempo, and the E effects (fine slides, glissando, waveforms, finetune, pattern loop, retrigger, note cut and
//! delay, pattern delay). Panning follows the Amiga's left, right, right, left, repeating, narrowed by
//! `separation`.
//!
//! Layout: 20 byte title; 31 samples of 30 bytes (22 name, length in words, finetune, volume, loop start and loop
//! length in words, all big-endian); song length; a restart byte; 128 order numbers; a 4 byte signature (`M.K.`,
//! `4CHN`, `6CHN`, `8CHN`, `FLT4`, `FLT8`, `nnCH`); the patterns (64 rows of `channels` 4 byte cells: sample,
//! period, effect); the 8-bit samples.

use std::collections::HashMap;

/// `ModSample`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSample {
    pub name: String,
    /// Frames.
    pub length: u32,
    /// -8..7
    pub finetune: i32,
    pub volume: u32,
    pub loop_start: u32,
    pub loop_length: u32,
    pub data: Vec<i8>,
}

/// One pattern cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct ModCell {
    pub sample: u32,
    pub period: u32,
    pub effect: u32,
    pub param: u32,
}

/// `ModSong`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSong {
    pub title: String,
    pub channels: u32,
    pub song_length: u32,
    pub orders: Vec<u8>,
    /// Per pattern, rows * channels cells.
    pub patterns: Vec<Vec<ModCell>>,
    pub samples: Vec<ModSample>,
}

/// `RenderedMod`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedMod {
    pub sample_rate: f64,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// The frame the song loops back to, when it ran into a row it had already played.
    pub loop_start_frame: usize,
}

/// `renderMod`'s options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderModOptions {
    /// Default 22050.
    pub sample_rate: f64,
    /// Default 0.5.
    pub separation: f64,
    /// Default 600.
    pub max_seconds: f64,
}

impl Default for RenderModOptions {
    fn default() -> Self {
        Self { sample_rate: 22050.0, separation: 0.5, max_seconds: 600.0 }
    }
}

/// A NUL-terminated, trimmed windows-1252 string.
fn c_string(bytes: &[u8]) -> String {
    let text = crate::text::decode_latin1(bytes);
    let text = match text.find('\0') {
        Some(at) => &text[..at],
        None => &text,
    };
    crate::text::js_trim(text).to_string()
}

/// The channel count a signature means, or 0. `modChannels`.
pub fn mod_channels(signature: &str) -> u32 {
    match signature {
        "M.K." | "M!K!" | "FLT4" | "4CHN" => 4,
        "6CHN" => 6,
        "8CHN" | "FLT8" | "OCTA" | "CD81" => 8,
        _ => {
            let b = signature.as_bytes();
            if b.len() == 4 && b[0].is_ascii_digit() && b[1].is_ascii_digit() && &b[2..] == b"CH" {
                ((b[0] - b'0') * 10 + (b[1] - b'0')) as u32
            } else {
                0
            }
        }
    }
}

/// Read a 31-sample module; `Ok(None)` when it is not one. `parseMod`.
///
/// The TS library cuts each sample out of the file with an `Int8Array` view, which throws a RangeError when a
/// truncated module's sample starts past the end of its buffer; that is `Err("RangeError")` here (for a module that
/// is a buffer of its own, as a file read alone is).
pub fn parse_mod(bytes: &[u8]) -> Result<Option<ModSong>, String> {
    if bytes.len() < 1084 {
        return Ok(None);
    }
    let channels = mod_channels(&crate::text::decode_latin1(&bytes[1080..1084]));
    if channels == 0 {
        return Ok(None);
    }
    let word = |at: usize| ((bytes[at] as u32) << 8) | bytes[at + 1] as u32;
    let mut samples = Vec::with_capacity(31);
    for i in 0..31 {
        let o = 20 + i * 30;
        let mut finetune = (bytes[o + 24] & 15) as i32;
        if finetune > 7 {
            finetune -= 16;
        }
        samples.push(ModSample {
            name: c_string(&bytes[o..o + 22]),
            length: word(o + 22) * 2,
            finetune,
            volume: (bytes[o + 25] as u32).min(64),
            loop_start: word(o + 26) * 2,
            loop_length: word(o + 28) * 2,
            data: Vec::new(),
        });
    }
    let song_length = (bytes[950] as u32).clamp(1, 128);
    let orders = bytes[952..1080].to_vec();
    let pattern_count = *orders.iter().max().unwrap() as usize + 1;
    let at_byte = |at: usize| bytes.get(at).copied().unwrap_or(0) as u32;
    let mut patterns = Vec::with_capacity(pattern_count);
    let mut at = 1084;
    for _ in 0..pattern_count {
        let mut cells = Vec::with_capacity(64 * channels as usize);
        for _ in 0..64 * channels {
            let (b0, b1, b2, b3) = (at_byte(at), at_byte(at + 1), at_byte(at + 2), at_byte(at + 3));
            cells.push(ModCell { sample: (b0 & 0xf0) | (b2 >> 4), period: ((b0 & 0x0f) << 8) | b1, effect: b2 & 0x0f, param: b3 });
            at += 4;
        }
        patterns.push(cells);
    }
    for s in &mut samples {
        if at > bytes.len() {
            return Err("RangeError".into());
        }
        let end = bytes.len().min(at + s.length as usize);
        s.data = bytes[at..end].iter().map(|&b| b as i8).collect();
        at += s.length as usize;
    }
    Ok(Some(ModSong { title: c_string(&bytes[0..20]), channels, song_length, orders, patterns, samples }))
}

/// Period for each note, finetune 0: C-1 to B-3 (ProTracker's table).
const PERIODS: [f64; 36] = [
    856.0, 808.0, 762.0, 720.0, 678.0, 640.0, 604.0, 570.0, 538.0, 508.0, 480.0, 453.0, 428.0, 404.0, 381.0, 360.0,
    339.0, 320.0, 302.0, 285.0, 269.0, 254.0, 240.0, 226.0, 214.0, 202.0, 190.0, 180.0, 170.0, 160.0, 151.0, 143.0,
    135.0, 127.0, 120.0, 113.0,
];
const PAULA: f64 = 3546894.6;

fn finetuned(period: f64, finetune: i32) -> f64 {
    crate::js::round(period * 2f64.powf(-finetune as f64 / 96.0))
}

/// The mix level of one channel at full volume, before the square root of the channel count. `MOD_MIX_GAIN`.
pub const MOD_MIX_GAIN: f64 = 1.35;

#[derive(Clone, Copy, Default)]
struct Wave {
    speed: i32,
    depth: i32,
    pos: i32,
}

#[derive(Clone, Default)]
struct Channel {
    sample: u32,
    period: f64,
    target: f64,
    volume: i32,
    pos: f64,
    portamento: f64,
    vibrato: Wave,
    tremolo: Wave,
    vibrato_wave: i32,
    tremolo_wave: i32,
    offset: f64,
    loop_row: i64,
    loop_count: i32,
    glissando: bool,
    cell: ModCell,
    active: bool,
    arp_index: usize,
    finetune: i32,
    pending_note: Option<(u32, u32)>,
}

/// The renderer's song position and the period tables it reads.
struct Player<'a> {
    song: &'a ModSong,
    sine: [f64; 32],
    /// `finetuned(PERIODS[i], f)` for f in -8..=7, row `f + 8`.
    tuned: [[f64; 36]; 16],
    speed: i64,
    tempo: f64,
    order: i64,
    row: i64,
    next_order: i64,
    next_row: i64,
    pattern_delay: i64,
}

impl Player<'_> {
    fn period_of_note(&self, i: usize, finetune: i32) -> f64 {
        match self.tuned.get((finetune + 8) as usize) {
            Some(row) if (-8..=7).contains(&finetune) => row[i],
            _ => finetuned(PERIODS[i], finetune),
        }
    }

    fn note_index_of(&self, period: f64, finetune: i32) -> usize {
        let (mut best, mut best_diff) = (0, f64::INFINITY);
        for i in 0..PERIODS.len() {
            let d = (self.period_of_note(i, finetune) - period).abs();
            if d < best_diff {
                best_diff = d;
                best = i;
            }
        }
        best
    }

    fn wave_value(&self, wave: i32, pos: i32) -> f64 {
        let p = pos & 31;
        match wave & 3 {
            1 => (255 - p * 8) as f64, // ramp down
            2 => 255.0,                // square
            _ => self.sine[p as usize], // sine
        }
    }

    fn trigger_note(&self, ch: &mut Channel, sample_no: u32, period: u32, tone_portamento: bool) {
        if sample_no > 0 {
            ch.sample = sample_no;
            if let Some(s) = self.song.samples.get(sample_no as usize - 1) {
                ch.volume = s.volume as i32;
                ch.finetune = s.finetune;
            }
        }
        if period > 0 {
            let base = self.note_index_of(period as f64, 0);
            let adjusted = self.period_of_note(base, ch.finetune);
            ch.target = adjusted;
            if !tone_portamento {
                ch.period = adjusted;
                ch.pos = 0.0;
                ch.active = true;
                if ch.vibrato_wave < 4 {
                    ch.vibrato.pos = 0;
                }
                if ch.tremolo_wave < 4 {
                    ch.tremolo.pos = 0;
                }
            }
        }
    }

    /// The note an arpeggio plays on `tick`.
    fn arpeggio(&self, ch: &mut Channel, tick: i64, x: i32, y: i32) {
        let from = if ch.target != 0.0 { ch.target } else { ch.period };
        let base = self.note_index_of(from, ch.finetune);
        let step = match tick % 3 {
            0 => 0,
            1 => x as usize,
            _ => y as usize,
        };
        ch.arp_index = (PERIODS.len() - 1).min(base + step);
    }

    /// `first` is the row's first tick; tick 0 without it starts a repeat of the row (EEx), which reads no cells and
    /// changes no position.
    fn do_row(&mut self, tick: i64, ch: &mut Channel, first: bool) {
        let ModCell { effect, param, .. } = ch.cell;
        let (x, y) = ((param >> 4) as i32, (param & 15) as i32);
        let clamp_period = |p: f64| p.clamp(113.0, 856.0);
        let slide = |v: i32, d: i32| (v + d).clamp(0, 64);
        let vol_delta = if x != 0 { x } else { -y };
        // E1x, E2x, EAx and EBx: once a row, and again each time EEx repeats it.
        let fine_slide = |ch: &mut Channel| match x {
            0x1 => ch.period = clamp_period(ch.period - y as f64),
            0x2 => ch.period = clamp_period(ch.period + y as f64),
            0xa => ch.volume = (ch.volume + y).min(64),
            0xb => ch.volume = (ch.volume - y).max(0),
            _ => {}
        };
        if first {
            match effect {
                0x0 => {
                    if param != 0 {
                        self.arpeggio(ch, 0, x, y);
                    }
                }
                0x3 => {
                    if param != 0 {
                        ch.portamento = param as f64;
                    }
                }
                0x4 => {
                    if x != 0 {
                        ch.vibrato.speed = x;
                    }
                    if y != 0 {
                        ch.vibrato.depth = y;
                    }
                }
                0x7 => {
                    if x != 0 {
                        ch.tremolo.speed = x;
                    }
                    if y != 0 {
                        ch.tremolo.depth = y;
                    }
                }
                0x9 => {
                    if param != 0 {
                        ch.offset = param as f64 * 256.0;
                    }
                }
                0xb => {
                    self.next_order = param as i64;
                    self.next_row = 0;
                }
                0xc => ch.volume = (param as i32).min(64),
                0xd => {
                    self.next_row = (x * 10 + y) as i64;
                    if self.next_order < 0 {
                        self.next_order = self.order + 1;
                    }
                }
                0xf => {
                    if param == 0 {
                        // Stop: treat as end.
                        self.next_order = self.song.song_length as i64;
                        self.next_row = 0;
                    } else if param < 32 {
                        self.speed = param as i64;
                    } else {
                        self.tempo = param as f64;
                    }
                }
                0xe => match x {
                    0x3 => ch.glissando = y != 0,
                    0x4 => ch.vibrato_wave = y,
                    0x5 => ch.finetune = if y > 7 { y - 16 } else { y },
                    0x6 => {
                        if y == 0 {
                            ch.loop_row = self.row;
                        } else if ch.loop_count == 0 {
                            ch.loop_count = y;
                            self.next_row = ch.loop_row;
                            if self.next_order < 0 {
                                self.next_order = self.order;
                            }
                        } else {
                            ch.loop_count -= 1;
                            if ch.loop_count > 0 {
                                self.next_row = ch.loop_row;
                                if self.next_order < 0 {
                                    self.next_order = self.order;
                                }
                            }
                        }
                    }
                    0x7 => ch.tremolo_wave = y,
                    0xe => self.pattern_delay = y as i64,
                    _ => fine_slide(ch),
                },
                _ => {}
            }
            if effect == 0x9 && ch.cell.period > 0 {
                ch.pos = ch.offset.min(1e9);
            }
            return;
        }
        match effect {
            0x0 => {
                if param != 0 {
                    self.arpeggio(ch, tick, x, y);
                }
            }
            0x1 => ch.period = clamp_period(ch.period - param as f64),
            0x2 => ch.period = clamp_period(ch.period + param as f64),
            0x3 | 0x5 => {
                if ch.target != 0.0 && ch.period != ch.target {
                    ch.period = if ch.period > ch.target {
                        ch.target.max(ch.period - ch.portamento)
                    } else {
                        ch.target.min(ch.period + ch.portamento)
                    };
                }
                if effect == 0x5 {
                    ch.volume = slide(ch.volume, vol_delta);
                }
            }
            0x4 | 0x6 => {
                // Speed and depth were set on tick 0.
                if effect == 0x6 {
                    ch.volume = slide(ch.volume, vol_delta);
                }
                ch.vibrato.pos = (ch.vibrato.pos + ch.vibrato.speed) & 63;
            }
            0x7 => ch.tremolo.pos = (ch.tremolo.pos + ch.tremolo.speed) & 63,
            0xa => ch.volume = slide(ch.volume, vol_delta),
            0xe => {
                if tick == 0 {
                    fine_slide(ch);
                }
                if x == 0x9 && y > 0 && tick % y as i64 == 0 {
                    ch.pos = 0.0;
                    ch.active = true;
                } else if x == 0xc && tick == y as i64 {
                    ch.volume = 0;
                } else if x == 0xd && tick == y as i64 {
                    if let Some((sample, period)) = ch.pending_note.take() {
                        self.trigger_note(ch, sample, period, false);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Play a module into a stereo buffer. `renderMod`.
///
/// Stops where the song ends, or runs into a row it has already played (the loop point), or after `max_seconds`.
pub fn render_mod(song: &ModSong, options: RenderModOptions) -> RenderedMod {
    let sample_rate = options.sample_rate;
    let separation = options.separation;
    let max_frames = (options.max_seconds * sample_rate).floor().max(0.0) as usize;
    let channel_count = song.channels as usize;
    let mut chans: Vec<Channel> = vec![Channel::default(); channel_count];
    let pan: Vec<f64> = (0..channel_count)
        .map(|i| if (i & 3) == 1 || (i & 3) == 2 { 0.5 + 0.5 * separation } else { 0.5 - 0.5 * separation })
        .collect();
    let mut sine = [0.0; 32];
    for (i, s) in sine.iter_mut().enumerate() {
        *s = crate::js::round(255.0 * (i as f64 * std::f64::consts::PI / 32.0).sin());
    }
    let mut tuned = [[0.0; 36]; 16];
    for (f, row) in tuned.iter_mut().enumerate() {
        for (i, p) in row.iter_mut().enumerate() {
            *p = finetuned(PERIODS[i], f as i32 - 8);
        }
    }
    let mut player = Player {
        song,
        sine,
        tuned,
        speed: 6,
        tempo: 125.0,
        order: 0,
        row: 0,
        next_order: -1,
        next_row: -1,
        pattern_delay: 0,
    };
    let (mut left, mut right): (Vec<f32>, Vec<f32>) = (Vec::new(), Vec::new());
    // Where each row was first played, by position and the channels' loop counters: a row an E6x loop repeats is not the
    // song looping.
    let mut visited: HashMap<(i64, i64, Vec<i32>), usize> = HashMap::new();
    let mut loop_start_frame: Option<usize> = None;
    // Channels add up as unrelated signals, not in step: their square root keeps a full song at about -16 dBFS
    // RMS, as loud as MTM2's WAV music.
    let mix_gain = MOD_MIX_GAIN / (channel_count.max(1) as f64).sqrt();

    while left.len() < max_frames {
        if player.order >= song.song_length as i64 {
            break;
        }
        let key = (player.order, player.row, chans.iter().map(|ch| ch.loop_count).collect());
        if let Some(&frame) = visited.get(&key) {
            loop_start_frame = Some(frame);
            break;
        }
        visited.insert(key, left.len());
        let pattern = song.patterns.get(song.orders[player.order as usize] as usize);
        player.next_order = -1;
        player.next_row = -1;
        player.pattern_delay = 0;
        // The row's cells.
        for (c, ch) in chans.iter_mut().enumerate() {
            let cell = pattern
                .and_then(|p| p.get(player.row as usize * channel_count + c))
                .copied()
                .unwrap_or_default();
            ch.cell = cell;
            if cell.effect == 0xe && cell.param >> 4 == 0xd && cell.param & 15 != 0 {
                ch.pending_note = Some((cell.sample, cell.period));
                continue;
            }
            player.trigger_note(ch, cell.sample, cell.period, cell.effect == 0x3 || cell.effect == 0x5);
        }
        // A speed change on a row applies to the rest of that row; so does its pattern delay (EEx), which repeats its
        // ticks.
        let mut tick = 0;
        while tick < player.speed * (player.pattern_delay + 1) {
            for ch in chans.iter_mut() {
                let t = tick % player.speed;
                player.do_row(t, ch, tick == 0);
            }
            let frames = crate::js::round((sample_rate * 2.5) / player.tempo) as usize;
            for _ in 0..frames {
                let (mut l, mut r) = (0.0f64, 0.0f64);
                for (c, ch) in chans.iter_mut().enumerate() {
                    let Some(smp) = (ch.sample as usize).checked_sub(1).and_then(|i| song.samples.get(i)) else {
                        continue;
                    };
                    if !ch.active || smp.data.is_empty() || ch.period == 0.0 {
                        continue;
                    }
                    let mut period = ch.period;
                    if ch.cell.effect == 0x0 && ch.cell.param != 0 {
                        period = player.period_of_note(ch.arp_index, ch.finetune);
                    }
                    if ch.cell.effect == 0x4 || ch.cell.effect == 0x6 {
                        let sign = if ch.vibrato.pos & 32 != 0 { -1.0 } else { 1.0 };
                        period += ((player.wave_value(ch.vibrato_wave, ch.vibrato.pos) * ch.vibrato.depth as f64)
                            / 128.0)
                            .trunc()
                            * sign;
                    }
                    let mut volume = ch.volume as f64;
                    if ch.cell.effect == 0x7 {
                        let sign = if ch.tremolo.pos & 32 != 0 { -1.0 } else { 1.0 };
                        volume += ((player.wave_value(ch.tremolo_wave, ch.tremolo.pos) * ch.tremolo.depth as f64)
                            / 64.0)
                            .trunc()
                            * sign;
                    }
                    let volume = volume.clamp(0.0, 64.0);
                    let step = PAULA / period.max(113.0) / sample_rate;
                    let i = ch.pos.floor() as usize;
                    let len = smp.data.len();
                    let looped = smp.loop_length > 2;
                    let mut value = smp.data[i.min(len - 1)] as f64 / 128.0;
                    if i + 1 < len || looped {
                        let loop_end = (smp.loop_start + smp.loop_length) as usize;
                        let next_index = if looped && i + 1 >= loop_end { smp.loop_start as usize } else { i + 1 };
                        let next_value = smp.data[next_index.min(len - 1)] as f64 / 128.0;
                        value += (next_value - value) * (ch.pos - i as f64);
                    }
                    let level = (value * volume) / 64.0 * mix_gain;
                    l += level * (1.0 - pan[c]);
                    r += level * pan[c];
                    ch.pos += step;
                    if looped {
                        let end = (smp.loop_start + smp.loop_length) as f64;
                        if ch.pos >= end {
                            ch.pos = smp.loop_start as f64 + ((ch.pos - end) % smp.loop_length as f64);
                        }
                    } else if ch.pos >= smp.length as f64 {
                        ch.active = false;
                    }
                }
                left.push(l.clamp(-1.0, 1.0) as f32);
                right.push(r.clamp(-1.0, 1.0) as f32);
            }
            if left.len() >= max_frames {
                break;
            }
            tick += 1;
        }
        // Where next.
        if player.next_order >= 0 || player.next_row >= 0 {
            if player.next_order >= 0 {
                player.order = player.next_order;
            } else {
                player.order += 1;
            }
            player.row = if player.next_row >= 0 { player.next_row } else { 0 };
            if player.row >= 64 {
                player.row = 0;
                player.order += 1;
            }
        } else {
            player.row += 1;
            if player.row >= 64 {
                player.row = 0;
                player.order += 1;
            }
        }
    }
    RenderedMod { sample_rate, left, right, loop_start_frame: loop_start_frame.unwrap_or(0) }
}
