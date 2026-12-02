//! Ports `src/video/smk.ts`: Smacker video (`.SMK`, RAD Game Tools), as Monster Truck Madness 1 and 2 ship their
//! intro, win and lose films (docs/SMK.md). Written from the format's public description; no Smacker code is used.
//!
//! - header (104 bytes): "SMK2" | "SMK4", width, height, frames, frame rate, flags, 7 audio buffer sizes, trees
//!   size, the four trees' table sizes, 7 audio rates, a spare word
//! - frame sizes: a u32 per frame (+1 with the ring frame flag); the low two bits are flags (bit 0: key frame)
//! - frame types: a byte per frame: bit 0 a palette chunk, bit n+1 audio track n
//! - trees: the four 16-bit Huffman trees (block map, block colours, full blocks, block types)
//! - frames: palette chunk, audio chunks, then the video bit stream
//!
//! Every bit stream reads least significant bit first. `open_smk(bytes)` reads the header and trees;
//! `SmkDecoder::next` decodes the frames in order into one 8-bit image (frames build on the one before) with its
//! palette, and the audio each track has in that frame.

use std::fmt;

/// `SmkAudioTrack`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmkAudioTrack {
    /// The track's index, 0 to 6.
    pub track: u32,
    pub rate: u32,
    /// 1 or 2.
    pub channels: u32,
    /// 8 or 16.
    pub bits: u32,
    /// Huffman-packed DPCM (else raw PCM).
    pub packed: bool,
}

/// `SmkInfo`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmkInfo {
    /// "SMK2" or "SMK4".
    pub version: &'static str,
    pub width: u32,
    pub height: u32,
    /// Frames to show (the ring frame, when there is one, is not counted).
    pub frames: u32,
    /// Milliseconds a frame.
    pub frame_ms: f64,
    /// Lines are doubled (or interlaced) when shown: the picture is `height * 2` high.
    pub doubled: bool,
    pub interlaced: bool,
    pub ring_frame: bool,
    pub audio: Vec<SmkAudioTrack>,
}

/// One track's audio in a frame: interleaved samples scaled to -1..1.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct SmkFrameAudio {
    pub track: u32,
    pub samples: Vec<f32>,
}

/// `SmkFrame`. `pixels` and `palette` borrow the decoder's own buffers, valid until the next frame.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmkFrame<'a> {
    pub index: u32,
    /// One palette index a pixel, `width * height`, row by row.
    pub pixels: &'a [u8],
    /// 256 RGB triples.
    pub palette: &'a [u8],
    /// Whether this frame changed the palette.
    pub palette_changed: bool,
    pub audio: Vec<SmkFrameAudio>,
}

/// A Smacker file that cannot be read. `SmkError` (a plain `Error` in TS, so its name is "Error").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmkError(pub String);

impl fmt::Display for SmkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SmkError {}

fn err<T>(message: &str) -> Result<T, SmkError> {
    Err(SmkError(message.to_string()))
}

const SIG2: u32 = 0x324b_4d53;
const SIG4: u32 = 0x344b_4d53; // "SMK2", "SMK4" read little-endian
const HEADER_BYTES: usize = 104;
const FLAG_RING: u32 = 1;
const FLAG_INTERLACE: u32 = 2;
const FLAG_DOUBLE: u32 = 4;
const AUDIO_PACKED: u32 = 0x8000_0000;
const AUDIO_PRESENT: u32 = 0x4000_0000;
const AUDIO_16: u32 = 0x2000_0000;
const AUDIO_STEREO: u32 = 0x1000_0000;
const AUDIO_BINK: u32 = 0x0800_0000;
const MONO: u32 = 0;
const FULL: u32 = 1;
const SKIP: u32 = 2;
const FILL: u32 = 3;
/// A node in a tree array: the low bits hold the size of its left (0) branch.
const NODE: u32 = 0x8000_0000;

/// Runs of blocks a block-type code stands for (its bits 2 to 7).
fn block_run(code: u32) -> usize {
    match code {
        0..=58 => code as usize + 1,
        _ => 128 << (code - 59),
    }
}

/// Least-significant-bit-first reader.
struct Bits<'a> {
    bit: usize,
    data: &'a [u8],
    end: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], start: usize, end: usize) -> Self {
        Self { bit: start * 8, data, end }
    }

    fn one(&mut self) -> Result<u32, SmkError> {
        if self.bit >= self.end * 8 {
            return err("Smacker bit stream ran out");
        }
        // Past the data the TS read is `undefined >> n`, 0.
        let byte = self.data.get(self.bit >> 3).copied().unwrap_or(0);
        let v = (byte >> (self.bit & 7)) as u32 & 1;
        self.bit += 1;
        Ok(v)
    }

    fn read(&mut self, n: u32) -> Result<u32, SmkError> {
        let mut v = 0u32;
        for i in 0..n {
            v |= self.one()? << i;
        }
        Ok(v)
    }
}

/// An 8-bit tree as an array: leaves hold their byte, nodes `NODE | left size`. A lone leaf reads no bits.
fn read_byte_tree(b: &mut Bits) -> Result<Vec<u32>, SmkError> {
    fn walk(b: &mut Bits, out: &mut Vec<u32>, depth: u32) -> Result<u32, SmkError> {
        if depth > 32 {
            return err("Smacker tree too deep");
        }
        if b.one()? == 0 {
            out.push(b.read(8)?);
            return Ok(1);
        }
        let at = out.len();
        out.push(0);
        let left = walk(b, out, depth + 1)?;
        out[at] = NODE | left;
        Ok(1 + left + walk(b, out, depth + 1)?)
    }
    let mut out = Vec::new();
    walk(b, &mut out, 0)?;
    Ok(out)
}

fn decode_tree(tree: &[u32], b: &mut Bits) -> Result<u32, SmkError> {
    let at = |i: usize| tree.get(i).copied().unwrap_or(0);
    let mut i = 0;
    while at(i) & NODE != 0 {
        if b.one()? != 0 {
            i += (at(i) & !NODE) as usize;
        }
        i += 1;
    }
    Ok(at(i))
}

/// A byte tree, or the one value a tree that is absent or a lone leaf stands for.
enum Half {
    Value(u32),
    Tree(Vec<u32>),
}

impl Half {
    fn read(b: &mut Bits) -> Result<Half, SmkError> {
        let tree = read_byte_tree(b)?;
        Ok(if tree.len() == 1 { Half::Value(tree[0]) } else { Half::Tree(tree) })
    }

    fn code(&self, b: &mut Bits) -> Result<u32, SmkError> {
        match self {
            Half::Value(v) => Ok(*v),
            Half::Tree(t) => decode_tree(t, b),
        }
    }
}

/// A 16-bit tree with its three-entry cache: escape leaves stand for the last three values decoded.
struct BigTree {
    values: Vec<u32>,
    /// The leaf indexes holding the cache, most recent first.
    last: [usize; 3],
}

fn read_big_tree(b: &mut Bits) -> Result<BigTree, SmkError> {
    if b.one()? == 0 {
        return Ok(BigTree { values: vec![0, 0, 0, 0], last: [1, 2, 3] });
    }
    let mut halves = Vec::with_capacity(2);
    for _ in 0..2 {
        if b.one()? == 0 {
            halves.push(Half::Value(0));
            continue;
        }
        let half = Half::read(b)?;
        b.one()?; // closing bit
        halves.push(half);
    }
    let escapes = [b.read(16)?, b.read(16)?, b.read(16)?];
    let mut last: [Option<usize>; 3] = [None; 3];
    let mut values = Vec::new();
    struct Ctx<'h> {
        halves: &'h [Half],
        escapes: [u32; 3],
    }
    fn walk(
        b: &mut Bits,
        ctx: &Ctx,
        values: &mut Vec<u32>,
        last: &mut [Option<usize>; 3],
        depth: u32,
    ) -> Result<u32, SmkError> {
        if depth > 64 {
            return err("Smacker tree too deep");
        }
        if b.one()? == 0 {
            let lo = ctx.halves[0].code(b)?;
            let hi = ctx.halves[1].code(b)?;
            let mut v = lo | (hi << 8);
            // A leaf with an escape value holds a cache entry (the last such leaf, when there are more).
            if let Some(e) = ctx.escapes.iter().position(|&x| x == v) {
                last[e] = Some(values.len());
                v = 0;
            }
            values.push(v);
            return Ok(1);
        }
        let at = values.len();
        values.push(0);
        let left = walk(b, ctx, values, last, depth + 1)?;
        values[at] = NODE | left;
        Ok(1 + left + walk(b, ctx, values, last, depth + 1)?)
    }
    walk(b, &Ctx { halves: &halves, escapes }, &mut values, &mut last, 0)?;
    b.one()?; // closing bit
    let mut fixed = [0; 3];
    for k in 0..3 {
        fixed[k] = match last[k] {
            Some(i) => i,
            None => {
                values.push(0);
                values.len() - 1
            }
        };
    }
    Ok(BigTree { values, last: fixed })
}

fn big_code(t: &mut BigTree, b: &mut Bits) -> Result<u32, SmkError> {
    let v = decode_tree(&t.values, b)?;
    let [a, c, d] = t.last;
    if v != t.values[a] {
        t.values[d] = t.values[c];
        t.values[c] = t.values[a];
        t.values[a] = v;
    }
    Ok(v)
}

fn reset_cache(t: &mut BigTree) {
    for k in t.last {
        t.values[k] = 0;
    }
}

/// A 6-bit palette level as 8 bits.
fn level(v: u8) -> u8 {
    ((v & 0x3f) << 2) | ((v & 0x3f) >> 4)
}

/// A u32 little-endian; bytes past the end read as 0, as the TS `undefined | ...` does.
fn u32le(d: &[u8], o: usize) -> u32 {
    let b = |k: usize| d.get(o + k).copied().unwrap_or(0) as u32;
    b(0) | b(1) << 8 | b(2) << 16 | b(3) << 24
}

/// The header and tables of a `.SMK`, and a decoder for its frames in order. `openSmk`'s result.
pub struct SmkDecoder<'a> {
    pub info: SmkInfo,
    bytes: &'a [u8],
    sizes: Vec<usize>,
    types: Vec<u8>,
    offsets: Vec<usize>,
    mmap: BigTree,
    mclr: BigTree,
    full: BigTree,
    kind: BigTree,
    pixels: Vec<u8>,
    palette: Vec<u8>,
    index: u32,
}

/// Read a `.SMK`'s header and trees. `openSmk`.
pub fn open_smk(bytes: &[u8]) -> Result<SmkDecoder<'_>, SmkError> {
    if bytes.len() < HEADER_BYTES {
        return err("Not a Smacker file: too short");
    }
    let sig = u32le(bytes, 0);
    if sig != SIG2 && sig != SIG4 {
        return err("Not a Smacker file");
    }
    let version = if sig == SIG4 { "SMK4" } else { "SMK2" };
    let (width, height, frames) = (u32le(bytes, 4), u32le(bytes, 8), u32le(bytes, 12));
    let rate = u32le(bytes, 16) as i32;
    let flags = u32le(bytes, 20);
    let trees_size = u32le(bytes, 52) as usize;
    let mut audio = Vec::new();
    for k in 0..7 {
        let a = u32le(bytes, 72 + k * 4);
        if a & AUDIO_PRESENT == 0 || a & 0xff_ffff == 0 {
            continue;
        }
        if a & AUDIO_BINK != 0 {
            continue; // Bink audio inside Smacker: not used by the games, not decoded
        }
        audio.push(SmkAudioTrack {
            track: k as u32,
            rate: a & 0xff_ffff,
            channels: if a & AUDIO_STEREO != 0 { 2 } else { 1 },
            bits: if a & AUDIO_16 != 0 { 16 } else { 8 },
            packed: a & AUDIO_PACKED != 0,
        });
    }
    let ring_frame = flags & FLAG_RING != 0;
    let total = frames as usize + ring_frame as usize;
    if width == 0 || height == 0 || width > 4096 || height > 4096 || frames == 0 || frames > 100_000 {
        return err("Smacker header out of range");
    }
    let mut at = HEADER_BYTES;
    if at + total * 5 + trees_size > bytes.len() {
        return err("Smacker file truncated");
    }
    let sizes: Vec<usize> = (0..total).map(|i| (u32le(bytes, at + i * 4) & !3) as usize).collect();
    at += total * 4;
    let types = bytes[at..at + total].to_vec();
    at += total;
    let mut tree_bits = Bits::new(bytes, at, at + trees_size);
    let mmap = read_big_tree(&mut tree_bits)?;
    let mclr = read_big_tree(&mut tree_bits)?;
    let full = read_big_tree(&mut tree_bits)?;
    let kind = read_big_tree(&mut tree_bits)?;
    at += trees_size;
    let mut offsets = Vec::with_capacity(total);
    for &size in &sizes {
        offsets.push(at);
        at += size;
    }

    let frame_ms = if rate > 0 {
        rate as f64
    } else if rate < 0 {
        -(rate as f64) / 100.0
    } else {
        100.0
    };
    let info = SmkInfo {
        version,
        width,
        height,
        frames,
        frame_ms,
        ring_frame,
        audio,
        doubled: flags & FLAG_DOUBLE != 0,
        interlaced: flags & FLAG_INTERLACE != 0,
    };
    Ok(SmkDecoder {
        info,
        bytes,
        sizes,
        types,
        offsets,
        mmap,
        mclr,
        full,
        kind,
        pixels: vec![0; (width * height) as usize],
        palette: vec![0; 768],
        index: 0,
    })
}

/// The header of a `.SMK` alone. `smkInfo`.
pub fn smk_info(bytes: &[u8]) -> Result<SmkInfo, SmkError> {
    Ok(open_smk(bytes)?.info)
}

impl<'a> SmkDecoder<'a> {
    fn decode_palette(&mut self, start: usize, end: usize) -> Result<(), SmkError> {
        let bytes = self.bytes;
        let byte = |o: usize| bytes.get(o).copied();
        let old = self.palette.clone();
        let (mut o, mut entry) = (start, 0usize);
        while entry < 256 && o < end {
            let t = bytes[o];
            if t & 0x80 != 0 {
                entry += (t & 0x7f) as usize + 1;
                o += 1;
            } else if t & 0x40 != 0 {
                let mut count = (t & 0x3f) as usize + 1;
                match byte(o + 1) {
                    Some(from) => {
                        let mut from = from as usize;
                        if from + count > 256 {
                            return err("Smacker palette copy out of range");
                        }
                        while count > 0 && entry < 256 {
                            count -= 1;
                            self.palette[entry * 3..entry * 3 + 3].copy_from_slice(&old[from * 3..from * 3 + 3]);
                            entry += 1;
                            from += 1;
                        }
                    }
                    // Past the file the TS source index is NaN: its copies are empty, the entries still advance.
                    None => {
                        while count > 0 && entry < 256 {
                            count -= 1;
                            entry += 1;
                        }
                    }
                }
                o += 2;
            } else {
                self.palette[entry * 3] = level(t);
                self.palette[entry * 3 + 1] = level(byte(o + 1).unwrap_or(0));
                self.palette[entry * 3 + 2] = level(byte(o + 2).unwrap_or(0));
                entry += 1;
                o += 3;
            }
        }
        Ok(())
    }

    fn decode_audio(&self, track: &SmkAudioTrack, start: usize, end: usize) -> Result<Vec<f32>, SmkError> {
        let bytes = self.bytes;
        if !track.packed {
            if track.bits == 8 {
                return Ok(bytes[start..end].iter().map(|&v| ((v as f64 - 128.0) / 128.0) as f32).collect());
            }
            let n = (end - start) >> 1;
            return Ok((0..n)
                .map(|i| {
                    let v = u16::from_le_bytes([bytes[start + i * 2], bytes[start + i * 2 + 1]]) as i16;
                    (v as f64 / 32768.0) as f32
                })
                .collect());
        }
        let unpacked = u32le(bytes, start) as usize;
        let mut b = Bits::new(bytes, start + 4, end);
        if b.one()? == 0 {
            return Ok(Vec::new());
        }
        let (stereo, sixteen) = (b.one()? as usize, b.one()? as usize);
        if stereo + 1 != track.channels as usize || (if sixteen != 0 { 16 } else { 8 }) != track.bits {
            return err("Smacker audio does not match its header");
        }
        let mut trees = Vec::new();
        for _ in 0..1 << (sixteen + stereo) {
            b.one()?;
            let tree = Half::read(&mut b)?;
            b.one()?;
            trees.push(tree);
        }
        let channels = stereo + 1;
        if sixteen != 0 {
            // `unpacked >> 1` on an int32 in TS.
            let n = ((unpacked as u32 as i32) >> 1).max(0) as usize;
            let mut out = Vec::with_capacity(n.min(1 << 24));
            let mut pred = [0u32; 2];
            for c in (0..=stereo).rev() {
                let v = b.read(16)?;
                pred[c] = ((v & 0xff) << 8) | (v >> 8);
            }
            let sample = |p: u32| (p as u16 as i16 as f64 / 32768.0) as f32;
            for &p in pred.iter().take(channels.min(n)) {
                out.push(sample(p));
            }
            for i in channels..n {
                let c = i & stereo;
                let delta = trees[c * 2].code(&mut b)? | (trees[c * 2 + 1].code(&mut b)? << 8);
                pred[c] = (pred[c] + delta) & 0xffff;
                out.push(sample(pred[c]));
            }
            out.resize(n, 0.0);
            return Ok(out);
        }
        let mut out = Vec::with_capacity(unpacked.min(1 << 24));
        let mut pred = [0u32; 2];
        for c in (0..=stereo).rev() {
            pred[c] = b.read(8)?;
        }
        let sample = |p: u32| ((p as f64 - 128.0) / 128.0) as f32;
        for &p in pred.iter().take(channels.min(unpacked)) {
            out.push(sample(p));
        }
        for i in channels..unpacked {
            let c = i & stereo;
            pred[c] = (pred[c] + trees[c].code(&mut b)?) & 0xff;
            out.push(sample(pred[c]));
        }
        out.resize(unpacked, 0.0);
        Ok(out)
    }

    fn decode_video(&mut self, start: usize, end: usize) -> Result<(), SmkError> {
        for t in [&mut self.mmap, &mut self.mclr, &mut self.full, &mut self.kind] {
            reset_cache(t);
        }
        let mut b = Bits::new(self.bytes, start, end);
        let width = self.info.width as usize;
        let bw = width >> 2;
        let blocks = bw * (self.info.height as usize >> 2);
        let smk4 = self.info.version == "SMK4";
        let pixels = &mut self.pixels;
        let mut put = |blk: usize, row: usize, col: usize, v: u32| {
            pixels[((blk / bw) * 4 + row) * width + (blk % bw) * 4 + col] = v as u8;
        };
        let mut blk = 0;
        while blk < blocks {
            let t = big_code(&mut self.kind, &mut b)?;
            let mut run = block_run((t >> 2) & 0x3f);
            match t & 3 {
                MONO => {
                    while run > 0 && blk < blocks {
                        let clr = big_code(&mut self.mclr, &mut b)?;
                        let mut map = big_code(&mut self.mmap, &mut b)?;
                        let (hi, lo) = (clr >> 8, clr & 0xff);
                        for r in 0..4 {
                            for c in 0..4 {
                                put(blk, r, c, if map & (1 << c) != 0 { hi } else { lo });
                            }
                            map >>= 4;
                        }
                        run -= 1;
                        blk += 1;
                    }
                }
                FULL => {
                    let mut mode = 0;
                    if smk4 {
                        mode = if b.one()? != 0 {
                            1
                        } else if b.one()? != 0 {
                            2
                        } else {
                            0
                        };
                    }
                    while run > 0 && blk < blocks {
                        if mode == 0 {
                            for r in 0..4 {
                                let right = big_code(&mut self.full, &mut b)?;
                                let left = big_code(&mut self.full, &mut b)?;
                                put(blk, r, 0, left & 0xff);
                                put(blk, r, 1, left >> 8);
                                put(blk, r, 2, right & 0xff);
                                put(blk, r, 3, right >> 8);
                            }
                        } else if mode == 1 {
                            for half in 0..2 {
                                let v = big_code(&mut self.full, &mut b)?;
                                for r in half * 2..half * 2 + 2 {
                                    put(blk, r, 0, v & 0xff);
                                    put(blk, r, 1, v & 0xff);
                                    put(blk, r, 2, v >> 8);
                                    put(blk, r, 3, v >> 8);
                                }
                            }
                        } else {
                            for half in 0..2 {
                                let right = big_code(&mut self.full, &mut b)?;
                                let left = big_code(&mut self.full, &mut b)?;
                                for r in half * 2..half * 2 + 2 {
                                    put(blk, r, 0, left & 0xff);
                                    put(blk, r, 1, left >> 8);
                                    put(blk, r, 2, right & 0xff);
                                    put(blk, r, 3, right >> 8);
                                }
                            }
                        }
                        run -= 1;
                        blk += 1;
                    }
                }
                SKIP => blk += run,
                _ => {
                    debug_assert_eq!(t & 3, FILL);
                    let colour = t >> 8;
                    while run > 0 && blk < blocks {
                        for r in 0..4 {
                            for c in 0..4 {
                                put(blk, r, c, colour);
                            }
                        }
                        run -= 1;
                        blk += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// The next frame, or `None` after the last shown one (the ring frame is not shown). `decoder.next()`.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<SmkFrame<'_>>, SmkError> {
        if self.index >= self.info.frames {
            return Ok(None);
        }
        let i = self.index as usize;
        self.index += 1;
        let bytes = self.bytes;
        let mut o = self.offsets[i];
        let end = o + self.sizes[i];
        if end > bytes.len() {
            return err("Smacker frame runs past the end of the file");
        }
        let kind = self.types[i];
        let mut palette_changed = false;
        if kind & 1 != 0 {
            let size = bytes.get(o).copied().unwrap_or(0) as usize * 4;
            if size == 0 || o + size > end {
                return err("Smacker palette chunk out of range");
            }
            self.decode_palette(o + 1, o + size)?;
            o += size;
            palette_changed = true;
        }
        let mut sound = Vec::new();
        for k in 0..7u32 {
            if kind as u32 & (2 << k) == 0 {
                continue;
            }
            let size = u32le(bytes, o) as usize;
            if size < 4 || o + size > end {
                return err("Smacker audio chunk out of range");
            }
            if let Some(track) = self.info.audio.iter().find(|a| a.track == k) {
                sound.push(SmkFrameAudio { track: k, samples: self.decode_audio(track, o + 4, o + size)? });
            }
            o += size;
        }
        self.decode_video(o, end)?;
        Ok(Some(SmkFrame {
            index: i as u32,
            pixels: &self.pixels,
            palette: &self.palette,
            palette_changed,
            audio: sound,
        }))
    }

    /// Back to the first frame (the picture and palette start again from black). `decoder.rewind()`.
    pub fn rewind(&mut self) {
        self.index = 0;
        self.pixels.fill(0);
        self.palette.fill(0);
    }
}
