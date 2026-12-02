//! Ports `src/texture/inflate.ts`: DEFLATE (RFC 1951) and zlib (RFC 1950) decompression for the PNG reader.
//!
//! Synchronous and dependency free: a straightforward canonical-Huffman decoder after Mark Adler's puff.c. Errors
//! are the TypeScript `RangeError` messages (`inflate: ...`).

const MAXBITS: usize = 15;
const LEN_BASE: [u32; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u32; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

type Result<T> = std::result::Result<T, String>;

fn err<T>(message: &str) -> Result<T> {
    Err(format!("inflate: {message}"))
}

struct Huffman {
    count: [u16; MAXBITS + 1],
    symbol: Vec<u16>,
}

fn build_huffman(lengths: &[u8]) -> Huffman {
    let mut count = [0u16; MAXBITS + 1];
    let mut symbol = vec![0u16; lengths.len()];
    for &l in lengths {
        count[l as usize] += 1;
    }
    let mut offs = [0u16; MAXBITS + 1];
    for len in 1..MAXBITS {
        offs[len + 1] = offs[len] + count[len];
    }
    for (s, &l) in lengths.iter().enumerate() {
        if l != 0 {
            symbol[offs[l as usize] as usize] = s as u16;
            offs[l as usize] += 1;
        }
    }
    Huffman { count, symbol }
}

fn fixed_tables() -> (Huffman, Huffman) {
    let mut l = [0u8; 288];
    l[..144].fill(8);
    l[144..256].fill(9);
    l[256..280].fill(7);
    l[280..].fill(8);
    (build_huffman(&l), build_huffman(&[5u8; 30]))
}

struct Inflater<'a> {
    src: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_cnt: u32,
    out: Vec<u8>,
}

impl Inflater<'_> {
    fn bits(&mut self, need: u32) -> Result<u32> {
        let mut val = self.bit_buf;
        while self.bit_cnt < need {
            let Some(&b) = self.src.get(self.pos) else { return err("unexpected end of data") };
            self.pos += 1;
            val |= (b as u32) << self.bit_cnt;
            self.bit_cnt += 8;
        }
        self.bit_buf = val >> need;
        self.bit_cnt -= need;
        Ok(val & ((1u32 << need) - 1))
    }

    fn decode(&mut self, h: &Huffman) -> Result<u16> {
        let (mut code, mut first, mut index) = (0i64, 0i64, 0i64);
        for len in 1..=MAXBITS {
            code |= self.bits(1)? as i64;
            let count = h.count[len] as i64;
            if code - count < first {
                return Ok(h.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        err("bad Huffman code")
    }

    fn stored(&mut self) -> Result<()> {
        self.bit_buf = 0;
        self.bit_cnt = 0;
        if self.pos + 4 > self.src.len() {
            return err("truncated stored block");
        }
        let s = &self.src[self.pos..];
        let len = s[0] as usize | (s[1] as usize) << 8;
        let nlen = s[2] as usize | (s[3] as usize) << 8;
        self.pos += 4;
        if len ^ 0xffff != nlen {
            return err("stored block length check failed");
        }
        if self.pos + len > self.src.len() {
            return err("truncated stored block");
        }
        self.out.extend_from_slice(&self.src[self.pos..self.pos + len]);
        self.pos += len;
        Ok(())
    }

    fn codes(&mut self, lit: &Huffman, dist: &Huffman) -> Result<()> {
        loop {
            let sym = self.decode(lit)? as usize;
            if sym < 256 {
                self.out.push(sym as u8);
            } else if sym == 256 {
                return Ok(());
            } else {
                let sym = sym - 257;
                if sym >= 29 {
                    return err("bad length symbol");
                }
                let len = (LEN_BASE[sym] + self.bits(LEN_EXTRA[sym])?) as usize;
                let ds = self.decode(dist)? as usize;
                if ds >= 30 {
                    return err("bad distance symbol");
                }
                let d = (DIST_BASE[ds] + self.bits(DIST_EXTRA[ds])?) as usize;
                if d > self.out.len() {
                    return err("distance too far back");
                }
                for _ in 0..len {
                    let b = self.out[self.out.len() - d];
                    self.out.push(b);
                }
            }
        }
    }

    fn dynamic(&mut self) -> Result<()> {
        let nlen = self.bits(5)? as usize + 257;
        let ndist = self.bits(5)? as usize + 1;
        let ncode = self.bits(4)? as usize + 4;
        if nlen > 286 || ndist > 30 {
            return err("bad dynamic block counts");
        }
        let mut lengths = [0u8; 320];
        for &at in &CL_ORDER[..ncode] {
            lengths[at] = self.bits(3)? as u8;
        }
        let lencode = build_huffman(&lengths[..19]);
        lengths.fill(0);
        let mut index = 0;
        while index < nlen + ndist {
            let sym = self.decode(&lencode)?;
            if sym < 16 {
                lengths[index] = sym as u8;
                index += 1;
                continue;
            }
            let mut len = 0;
            let rep = if sym == 16 {
                if index == 0 {
                    return err("repeat with no previous length");
                }
                len = lengths[index - 1];
                3 + self.bits(2)?
            } else if sym == 17 {
                3 + self.bits(3)?
            } else {
                11 + self.bits(7)?
            } as usize;
            if index + rep > nlen + ndist {
                return err("too many lengths");
            }
            lengths[index..index + rep].fill(len);
            index += rep;
        }
        if lengths[256] == 0 {
            return err("no end-of-block code");
        }
        let lit = build_huffman(&lengths[..nlen]);
        let dist = build_huffman(&lengths[nlen..nlen + ndist]);
        self.codes(&lit, &dist)
    }

    fn run(mut self) -> Result<Vec<u8>> {
        loop {
            let last = self.bits(1)?;
            match self.bits(2)? {
                0 => self.stored()?,
                1 => {
                    let (lit, dist) = fixed_tables();
                    self.codes(&lit, &dist)?
                }
                2 => self.dynamic()?,
                _ => return err("bad block type 3"),
            }
            if last != 0 {
                return Ok(self.out);
            }
        }
    }
}

/// Decompress a raw DEFLATE stream starting at `start`. `size_hint` presizes the output. `inflateRaw`.
pub fn inflate_raw(data: &[u8], start: usize, size_hint: Option<usize>) -> Result<Vec<u8>> {
    let hint = size_hint.unwrap_or(data.len() * 4).clamp(1024, 1 << 26);
    Inflater { src: data, pos: start, bit_buf: 0, bit_cnt: 0, out: Vec::with_capacity(hint) }.run()
}

/// Decompress a zlib stream (2-byte header, DEFLATE body; the Adler-32 trailer is not checked). `inflateZlib`.
pub fn inflate_zlib(data: &[u8], size_hint: Option<usize>) -> Result<Vec<u8>> {
    if data.len() < 2 {
        return err("zlib stream too short");
    }
    let (cmf, flg) = (data[0] as u32, data[1] as u32);
    if cmf & 15 != 8 || ((cmf << 8) | flg) % 31 != 0 {
        return err("not a zlib stream");
    }
    if flg & 0x20 != 0 {
        return err("zlib preset dictionary not supported");
    }
    inflate_raw(data, 2, size_hint)
}
