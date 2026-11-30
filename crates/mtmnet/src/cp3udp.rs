//! Community Patch 3's direct connect datagrams: a 20-byte header and a payload, little-endian.
//!
//! Ports the OpenMTM2 Server project's `cp3udp/codec.js`, written from OpenMTM2's `docs/MONSTER_EXE_ANALYSIS.md`
//! 14.5. CP3's author published no source code; this follows that description.
//!
//! ```text
//!     0 u32 "MTU3"   4 u8 type   5 u8 0   6 u16 payload length
//!     8 u32 A (sequence, or a clock)   12 u32 B (the sender's ID)   16 u32 C (the target, 0 for all)
//! ```
//!
//! Pure: byte slices in, values out.

use std::fmt;
use std::net::Ipv4Addr;

/// "MTU3" read as a little-endian u32. JS: `codec.js` `MAGIC`.
pub const MAGIC: u32 = 0x3355_544d;
/// The header's length. JS: `codec.js` `HEADER`.
pub const HEADER: usize = 20;
/// The most payload a datagram carries. JS: `codec.js` `MAX_PAYLOAD`.
pub const MAX_PAYLOAD: usize = 1200;
/// The most payload a reliable message may carry. JS: `codec.js` `MAX_RELIABLE`.
pub const MAX_RELIABLE: usize = 1024;
/// CP3's default port (`[Network] Port`). JS: `codec.js` `DEFAULT_PORT`.
pub const DEFAULT_PORT: u16 = 2350;
/// The host's ID; joiners count from 2. JS: `codec.js` `HOST_ID`.
pub const HOST_ID: u32 = 1;
/// Most peers a host holds, and most entries a roster carries. JS: `codec.js` `MAX_PEERS`.
pub const MAX_PEERS: usize = 8;
/// The name field of a join. JS: `codec.js` `NAME_BYTES`.
pub const NAME_BYTES: usize = 32;

/// Datagram types. JS: `codec.js` `TYPE`.
pub mod kind {
    pub const DATA: u8 = 1;
    pub const RELIABLE: u8 = 2;
    pub const ACK: u8 = 3;
    pub const CONNECT: u8 = 4;
    pub const CONNECTED: u8 = 5;
    pub const JOIN: u8 = 6;
    pub const WELCOME: u8 = 7;
    pub const LEAVE: u8 = 8;
    pub const PING: u8 = 9;
    pub const PONG: u8 = 10;
    pub const ROSTER: u8 = 11;
}

/// A payload over [`MAX_PAYLOAD`]. JS: the error `codec.js` `encode` throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayloadTooLarge;

impl fmt::Display for PayloadTooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Payload too large")
    }
}

impl std::error::Error for PayloadTooLarge {}

/// One datagram's fields; the payload borrowed from the bytes it was read from (or to be written).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Datagram<'a> {
    /// One of [`kind`]'s values.
    pub kind: u8,
    /// A sequence number, or a clock.
    pub a: u32,
    /// The sender's ID.
    pub b: u32,
    /// The target, 0 for all.
    pub c: u32,
    pub payload: &'a [u8],
}

impl<'a> Datagram<'a> {
    /// A datagram of `kind` with A, B and C 0 and no payload, as `codec.js`'s defaults.
    pub fn new(kind: u8) -> Self {
        Datagram { kind, a: 0, b: 0, c: 0, payload: &[] }
    }
}

/// One datagram's bytes. JS: `codec.js` `encode`.
pub fn encode(d: &Datagram<'_>) -> Result<Vec<u8>, PayloadTooLarge> {
    if d.payload.len() > MAX_PAYLOAD {
        return Err(PayloadTooLarge);
    }
    let mut out = Vec::with_capacity(HEADER + d.payload.len());
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.push(d.kind);
    out.push(0);
    out.extend_from_slice(&(d.payload.len() as u16).to_le_bytes());
    out.extend_from_slice(&d.a.to_le_bytes());
    out.extend_from_slice(&d.b.to_le_bytes());
    out.extend_from_slice(&d.c.to_le_bytes());
    out.extend_from_slice(d.payload);
    Ok(out)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// A datagram's fields, or `None` when it is not one (under 20 bytes, or no magic). The payload is cut to its
/// length field, as CP3 does, and to what arrived. JS: `codec.js` `decode`.
pub fn decode(bytes: &[u8]) -> Option<Datagram<'_>> {
    if bytes.len() < HEADER || u32_at(bytes, 0) != MAGIC {
        return None;
    }
    let length = usize::from(u16::from_le_bytes([bytes[6], bytes[7]])).min(bytes.len() - HEADER);
    Some(Datagram {
        kind: bytes[4],
        a: u32_at(bytes, 8),
        b: u32_at(bytes, 12),
        c: u32_at(bytes, 16),
        payload: &bytes[HEADER..HEADER + length],
    })
}

/// A join's name: up to 31 UTF-16 units, each kept to its low byte, NUL-padded to 32 bytes. JS: `codec.js` `nameBytes`.
pub fn name_bytes(name: &str) -> [u8; NAME_BYTES] {
    let mut out = [0; NAME_BYTES];
    for (slot, unit) in out.iter_mut().zip(name.encode_utf16().take(NAME_BYTES - 1)) {
        *slot = unit as u8;
    }
    out
}

/// A join's name back: the bytes up to the first NUL, at most 31, each as the character of that code (Latin-1).
/// JS: `codec.js` `readName`.
pub fn read_name(bytes: &[u8]) -> String {
    bytes.iter().take(NAME_BYTES - 1).take_while(|&&b| b != 0).map(|&b| char::from(b)).collect()
}

/// An ID as a payload (u32). JS: `codec.js` `idPayload`.
pub fn id_payload(id: u32) -> [u8; 4] {
    id.to_le_bytes()
}

/// The ID a payload starts with, 0 when it is under 4 bytes. JS: `codec.js` `readId`.
pub fn read_id(payload: &[u8]) -> u32 {
    if payload.len() >= 4 {
        u32_at(payload, 0)
    } else {
        0
    }
}

/// One peer in the host's roster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RosterEntry {
    pub id: u32,
    pub ip: Ipv4Addr,
    pub port: u16,
}

/// The host's roster: u32 n, then n x { u32 ID, IPv4 address, u16 port }, address and port in network order. At
/// most [`MAX_PEERS`] entries go; the rest are left out. JS: `codec.js` `encodeRoster`.
pub fn encode_roster(peers: &[RosterEntry]) -> Vec<u8> {
    let list = &peers[..peers.len().min(MAX_PEERS)];
    let mut out = Vec::with_capacity(4 + list.len() * 10);
    out.extend_from_slice(&(list.len() as u32).to_le_bytes());
    for p in list {
        out.extend_from_slice(&p.id.to_le_bytes());
        out.extend_from_slice(&p.ip.octets());
        out.extend_from_slice(&p.port.to_be_bytes());
    }
    out
}

/// A roster read: at most [`MAX_PEERS`] entries, whatever its count says; `None` when the entries it counts (up to
/// 8) are not all there. JS: `codec.js` `decodeRoster`.
pub fn decode_roster(payload: &[u8]) -> Option<Vec<RosterEntry>> {
    if payload.len() < 4 {
        return None;
    }
    let n = (u32_at(payload, 0) as usize).min(MAX_PEERS);
    if 4 + n * 10 > payload.len() {
        return None;
    }
    Some(
        (0..n)
            .map(|i| {
                let at = 4 + i * 10;
                RosterEntry {
                    id: u32_at(payload, at),
                    ip: Ipv4Addr::new(payload[at + 4], payload[at + 5], payload[at + 6], payload[at + 7]),
                    port: u16::from_be_bytes([payload[at + 8], payload[at + 9]]),
                }
            })
            .collect(),
    )
}
