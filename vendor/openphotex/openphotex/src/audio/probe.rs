//! Ports `src/audio/probe.ts`: sound files by their first bytes (RIFF WAVE, Ogg Vorbis or Opus, MPEG audio).
//!
//! Nothing here decodes sound; a reader learns which format a file is and the sample rate it was made at, which
//! `.KLP` loop points (counted in the file's own samples) need once a decoder has resampled the sound.
//!
//! - WAV: "RIFF", size, "WAVE", then chunks; "fmt " holds format, channels, then the rate (32-bit LE).
//! - Ogg: pages start "OggS"; the first page's segment count is byte 26, its first packet follows the segment
//!   table. A Vorbis identification packet is 0x01 "vorbis", version (4), channels (1), rate (4, LE). An Opus head
//!   is "OpusHead"; Opus always decodes at 48000 Hz.
//! - MP3: an optional ID3v2 tag ("ID3", version, flags, a 28-bit sync-safe size, a 10 byte footer when flag 0x10
//!   is set), then frames: 11 sync bits, the version (MPEG 1, 2 or 2.5), the layer, and a sample rate index giving
//!   44100, 48000 or 32000 Hz for MPEG 1, half that for 2, a quarter for 2.5.

/// `AudioFormat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Wav,
    Ogg,
    Mp3,
}

/// The format of a sound file, or `None` when it is none of WAV, Ogg and MP3. `detectAudioFormat`.
pub fn detect_audio_format(bytes: &[u8]) -> Option<AudioFormat> {
    if ascii(bytes, 0, b"RIFF") && ascii(bytes, 8, b"WAVE") {
        return Some(AudioFormat::Wav);
    }
    if ascii(bytes, 0, b"OggS") {
        return Some(AudioFormat::Ogg);
    }
    mp3_frame_at(bytes, id3_end(bytes)).map(|_| AudioFormat::Mp3)
}

/// The rate, in samples per second, the file was made at; `None` when it cannot be read. `audioSampleRate`.
pub fn audio_sample_rate(bytes: &[u8]) -> Option<u32> {
    match detect_audio_format(bytes)? {
        AudioFormat::Wav => wav_rate(bytes),
        AudioFormat::Ogg => ogg_rate(bytes),
        AudioFormat::Mp3 => mp3_frame_at(bytes, id3_end(bytes)),
    }
}

/// Whether `bytes[at..]` starts with `text` (false when it runs past the end).
fn ascii(bytes: &[u8], at: usize, text: &[u8]) -> bool {
    bytes.get(at..at.saturating_add(text.len())) == Some(text)
}

fn u32le(bytes: &[u8], at: usize) -> u32 {
    let b = |k: usize| bytes.get(at + k).copied().unwrap_or(0) as u32;
    b(0) | b(1) << 8 | b(2) << 16 | b(3) << 24
}

fn wav_rate(bytes: &[u8]) -> Option<u32> {
    let mut at: u64 = 12;
    while at + 8 <= bytes.len() as u64 {
        let a = at as usize;
        let size = u32le(bytes, a + 4) as u64;
        if ascii(bytes, a, b"fmt ") {
            return if a + 16 <= bytes.len() { Some(u32le(bytes, a + 12)).filter(|&r| r != 0) } else { None };
        }
        at += 8 + size + (size & 1);
    }
    None
}

fn ogg_rate(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 27 {
        return None;
    }
    let packet = 27 + bytes[26] as usize;
    if bytes.get(packet) == Some(&1) && ascii(bytes, packet + 1, b"vorbis") && packet + 16 <= bytes.len() {
        return Some(u32le(bytes, packet + 12)).filter(|&r| r != 0);
    }
    ascii(bytes, packet, b"OpusHead").then_some(48000)
}

/// Where the audio starts: after an ID3v2 tag, or 0.
fn id3_end(bytes: &[u8]) -> usize {
    if !ascii(bytes, 0, b"ID3") || bytes.len() < 10 {
        return 0;
    }
    let size = ((bytes[6] as usize & 0x7f) << 21)
        | ((bytes[7] as usize & 0x7f) << 14)
        | ((bytes[8] as usize & 0x7f) << 7)
        | (bytes[9] as usize & 0x7f);
    10 + size + if bytes[5] & 0x10 != 0 { 10 } else { 0 }
}

const MPEG1_RATES: [u32; 3] = [44100, 48000, 32000];

/// The sample rate of an MPEG audio frame header at `at`, or `None` when there is none.
fn mp3_frame_at(bytes: &[u8], at: usize) -> Option<u32> {
    let h = bytes.get(at..at + 4)?;
    let (b1, b2) = (h[1], h[2]);
    if h[0] != 0xff || (b1 & 0xe0) != 0xe0 {
        return None;
    }
    let (version, layer, rate, bitrate) = ((b1 >> 3) & 3, (b1 >> 1) & 3, (b2 >> 2) & 3, b2 >> 4);
    if version == 1 || layer == 0 || rate == 3 || bitrate == 15 {
        return None;
    }
    let base = MPEG1_RATES[rate as usize];
    Some(match version {
        3 => base,
        2 => base / 2,
        _ => base / 4,
    })
}
