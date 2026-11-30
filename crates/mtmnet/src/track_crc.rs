//! The game's track checksum (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 14.2, 0x569e50): CRC-32/MPEG-2 over the whole POD
//! that holds the track's SIT. Polynomial 0x04C11DB7, most significant bit first, initial value 0xFFFFFFFF, no final
//! XOR. Sent in packet 0x25 and used by rooms to tell two copies of a track apart. Ports OpenMTM2
//! `src/net/vendor/mtmnet/track-crc.js`, generated from OpenMTM2 Server 0.4.3 `protocol/track-crc.js`.

/// The byte table (`TABLE`).
const TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ 0x04c1_1db7 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// Start a running checksum (`crcStart`).
pub const fn crc_start() -> u32 {
    0xffff_ffff
}

/// Feed bytes into a running checksum; returns the new value (`crcUpdate`).
pub fn crc_update(crc: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(crc, |c, &b| (c << 8) ^ TABLE[((c >> 24) ^ b as u32) as usize & 0xff])
}

/// The checksum of a whole buffer (`trackCrc`).
pub fn track_crc(bytes: &[u8]) -> u32 {
    crc_update(crc_start(), bytes)
}
