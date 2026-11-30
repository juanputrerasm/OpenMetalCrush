//! DirectPlay 4 over TCP/IP, the messages, as classic Monster Truck Madness 2 uses them.
//!
//! Ports the OpenMTM2 Server project's `dplay/codec.js`, itself written from Microsoft's open specification
//! [MC-DPL4CS] "DirectPlay 4 Protocol: Core and Service Providers" (the section numbers below are its). Only what
//! MTM2 needs: no groups of its own, no security, no reliable protocol ([MC-DPL4R]), no fragmenting.
//!
//! Framing (2.1, 2.2.6):
//! - Every message sent over TCP, and every system message over UDP, starts with a 20-byte prefix: u32 size (low
//!   20 bits, the whole message) | token << 20 (0xFAB), then a SOCKADDR_IN holding the sender's TCP listening port
//!   and the address 0.0.0.0 ("use where it came from").
//! - A system message follows: 'play', u16 command, u16 dialect version, then its fields. Every offset inside a
//!   message counts from the 'play' signature.
//! - A player (game) message has no 'play': u32 idFrom, u32 idTo, the game's bytes. Over UDP it is sent bare, with
//!   no prefix; over TCP the prefix still frames it.
//!
//! Little-endian except the port and address inside a SOCKADDR_IN, which are network order. Strings are
//! NUL-terminated UTF-16LE.
//!
//! Pure: byte slices in, values out. Where `codec.js` throws on a malformed message (a `DataView` read past the
//! end), the decoders here return an error for exactly the same inputs. Offsets inside a message are read as u64,
//! so a hostile offset never wraps. One departure: decoded text is a Rust `String`, so a lone UTF-16 surrogate,
//! which a JS string keeps, becomes U+FFFD.

use std::collections::BTreeSet;
use std::fmt;
use std::net::Ipv4Addr;
use std::ops::RangeInclusive;

/// `'play'`, the system message signature. JS: `codec.js` `SIGNATURE`.
pub const SIGNATURE: u32 = 0x7961_6c70;

/// Prefix tokens (2.1). JS: `codec.js` `TOKEN`.
pub mod token {
    /// A message from a remote machine.
    pub const REMOTE: u16 = 0xfab;
    /// A forwarded message.
    pub const FORWARD: u16 = 0xcab;
    /// A message from a server.
    pub const SERVER: u16 = 0xbab;
}

/// The prefix's length. JS: `codec.js` `PREFIX`.
pub const PREFIX: usize = 20;
/// The prefix and the system message header. JS: `codec.js` `HEADER`.
pub const HEADER: usize = 28;
/// The port games are found on (1.9). JS: `codec.js` `ENUM_PORT`.
pub const ENUM_PORT: u16 = 47624;
/// The TCP ports peers listen in (2.1). JS: `codec.js` `PORT_RANGE.tcp`.
pub const TCP_PORTS: RangeInclusive<u16> = 2300..=2350;
/// The UDP ports peers listen in (2.1). JS: `codec.js` `PORT_RANGE.udp`.
pub const UDP_PORTS: RangeInclusive<u16> = 2350..=2400;

/// Dialect versions (2.2.3). JS: `codec.js` `VERSION`.
pub mod version {
    pub const DX6: u16 = 9;
    pub const DX61: u16 = 10;
    pub const DX61A: u16 = 11;
    pub const DX71: u16 = 12;
    pub const DX8: u16 = 13;
    pub const DX9: u16 = 14;
}

/// Command values (2.2.6). JS: `codec.js` `CMD`.
pub mod cmd {
    pub const ENUMSESSIONSREPLY: u16 = 0x01;
    pub const ENUMSESSIONS: u16 = 0x02;
    pub const ENUMPLAYERSREPLY: u16 = 0x03;
    pub const ENUMPLAYER: u16 = 0x04;
    pub const REQUESTPLAYERID: u16 = 0x05;
    pub const REQUESTGROUPID: u16 = 0x06;
    pub const REQUESTPLAYERREPLY: u16 = 0x07;
    pub const CREATEPLAYER: u16 = 0x08;
    pub const CREATEGROUP: u16 = 0x09;
    pub const PLAYERMESSAGE: u16 = 0x0a;
    pub const DELETEPLAYER: u16 = 0x0b;
    pub const DELETEGROUP: u16 = 0x0c;
    pub const ADDPLAYERTOGROUP: u16 = 0x0d;
    pub const DELETEPLAYERFROMGROUP: u16 = 0x0e;
    pub const PLAYERDATACHANGED: u16 = 0x0f;
    pub const PLAYERNAMECHANGED: u16 = 0x10;
    pub const GROUPDATACHANGED: u16 = 0x11;
    pub const GROUPNAMECHANGED: u16 = 0x12;
    pub const ADDFORWARDREQUEST: u16 = 0x13;
    pub const PACKET: u16 = 0x15;
    pub const PING: u16 = 0x16;
    pub const PINGREPLY: u16 = 0x17;
    pub const YOUAREDEAD: u16 = 0x18;
    pub const PLAYERWRAPPER: u16 = 0x19;
    pub const SESSIONDESCCHANGED: u16 = 0x1a;
    pub const CHALLENGE: u16 = 0x1c;
    pub const ACCESSGRANTED: u16 = 0x1d;
    pub const LOGONDENIED: u16 = 0x1e;
    pub const AUTHERROR: u16 = 0x1f;
    pub const NEGOTIATE: u16 = 0x20;
    pub const CHALLENGERESPONSE: u16 = 0x21;
    pub const SIGNED: u16 = 0x22;
    pub const ADDFORWARDREPLY: u16 = 0x24;
    pub const ASK4MULTICAST: u16 = 0x25;
    pub const ASK4MULTICASTGUARANTEED: u16 = 0x26;
    pub const ADDSHORTCUTTOGROUP: u16 = 0x27;
    pub const DELETEGROUPFROMGROUP: u16 = 0x28;
    pub const SUPERENUMPLAYERSREPLY: u16 = 0x29;
    pub const KEYEXCHANGE: u16 = 0x2b;
    pub const KEYEXCHANGEREPLY: u16 = 0x2c;
    pub const CHAT: u16 = 0x2d;
    pub const ADDFORWARD: u16 = 0x2e;
    pub const ADDFORWARDACK: u16 = 0x2f;
    pub const PACKET2_DATA: u16 = 0x30;
    pub const PACKET2_ACK: u16 = 0x31;
    pub const IAMNAMESERVER: u16 = 0x35;
    pub const VOICE: u16 = 0x36;
    pub const MULTICASTDELIVERY: u16 = 0x37;
    pub const CREATEPLAYERVERIFY: u16 = 0x38;
}

/// Player flags (2.2.2): system player, name server (host), in a group (every system player), local.
/// JS: `codec.js` `PLAYER`.
pub mod player {
    pub const SYSTEM: u32 = 0x1;
    pub const NAMESERVER: u32 = 0x2;
    pub const INGROUP: u32 = 0x4;
    pub const LOCAL: u32 = 0x8;
}

/// Session flags (2.2.5), as the DirectPlay headers number them. MTM2 hosts with 0x46. JS: `codec.js` `SESSION`.
pub mod session {
    pub const NEWPLAYERSDISABLED: u32 = 0x1;
    pub const MIGRATEHOST: u32 = 0x4;
    pub const NOMESSAGEID: u32 = 0x8;
    pub const JOINDISABLED: u32 = 0x20;
    pub const KEEPALIVE: u32 = 0x40;
    pub const NODATAMESSAGES: u32 = 0x80;
    pub const SECURESERVER: u32 = 0x100;
    pub const PRIVATE: u32 = 0x200;
    pub const PASSWORDREQUIRED: u32 = 0x400;
    pub const MULTICASTSERVER: u32 = 0x800;
    pub const CLIENTSERVER: u32 = 0x1000;
    pub const DIRECTPLAYPROTOCOL: u32 = 0x2000;
}

/// EnumSessions flags (2.2.29). JS: `codec.js` `ENUM`.
pub mod enum_flags {
    pub const AVAILABLE: u32 = 0x1;
    pub const ALL: u32 = 0x2;
    pub const PASSWORDREQUIRED: u32 = 0x40;
}

/// HRESULTs used. JS: `codec.js` `DPERR`.
pub mod dperr {
    pub const OK: u32 = 0;
    pub const NONEWPLAYERS: u32 = 0x8877_014a;
    /// What the provider answers a wrong password with (`provider.js` `onAddForwardRequest`).
    pub const INVALIDPASSWORD: u32 = 0x8877_0154;
}

// ---- Errors ----

/// Why a message could not be read. JS: the errors `codec.js` throws (a `DataView` `RangeError` is `OutOfBounds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// A field lies past the end of the message.
    OutOfBounds,
    /// A system message without `'play'`.
    NoSignature,
    /// A player message under 8 bytes.
    TooShort,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecodeError::OutOfBounds => "a field lies past the end of the message",
            DecodeError::NoSignature => "no 'play' signature",
            DecodeError::TooShort => "player message too short",
        })
    }
}

impl std::error::Error for DecodeError {}

/// A GUID that is not 32 hex digits. JS: the error `codec.js` `guidBytes` throws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadGuid(pub String);

impl fmt::Display for BadGuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bad GUID {}", self.0)
    }
}

impl std::error::Error for BadGuid {}

/// A TCP stream that is not DirectPlay (a bad token or size): the connection is to be closed.
/// JS: the error `codec.js` `createStreamReader` throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotDirectPlay;

impl fmt::Display for NotDirectPlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Not a DirectPlay stream")
    }
}

impl std::error::Error for NotDirectPlay {}

// ---- Reading ----

/// Little-endian reads at u64 offsets, failing past the end as a `DataView` does.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
    fn get<const N: usize>(&self, at: u64) -> Result<[u8; N], DecodeError> {
        let end = at.checked_add(N as u64).ok_or(DecodeError::OutOfBounds)?;
        if end > self.len() {
            return Err(DecodeError::OutOfBounds);
        }
        let at = at as usize;
        let mut out = [0; N];
        out.copy_from_slice(&self.0[at..at + N]);
        Ok(out)
    }
    fn u8(&self, at: u64) -> Result<u8, DecodeError> {
        Ok(self.get::<1>(at)?[0])
    }
    fn u16(&self, at: u64) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.get(at)?))
    }
    fn u32(&self, at: u64) -> Result<u32, DecodeError> {
        Ok(u32::from_le_bytes(self.get(at)?))
    }
    fn be16(&self, at: u64) -> Result<u16, DecodeError> {
        Ok(u16::from_be_bytes(self.get(at)?))
    }
    fn be32(&self, at: u64) -> Result<u32, DecodeError> {
        Ok(u32::from_be_bytes(self.get(at)?))
    }
    /// `bytes.slice(from, to)`: clamped, never failing.
    fn slice(&self, from: u64, to: u64) -> Vec<u8> {
        let len = self.len();
        let (from, to) = (from.min(len) as usize, to.min(len) as usize);
        if from >= to {
            Vec::new()
        } else {
            self.0[from..to].to_vec()
        }
    }
}

// ---- Small pieces ----

/// A GUID's 16 bytes in wire order (Data1-3 little-endian).
pub type Guid = [u8; 16];

/// The null GUID. JS: `codec.js` `GUID_NULL`.
pub const GUID_NULL: Guid = [0; 16];

/// A GUID string "{6CD1C6E0-96FB-11D1-A268-00A024F2C995}" as its 16 bytes (Data1-3 little-endian). Braces and
/// dashes anywhere are ignored; 32 hex digits must remain. JS: `codec.js` `guidBytes`.
pub fn guid_bytes(text: &str) -> Result<Guid, BadGuid> {
    let hex: Vec<u8> = text.bytes().filter(|c| !matches!(c, b'{' | b'}' | b'-')).collect();
    if hex.len() != 32 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return Err(BadGuid(text.to_owned()));
    }
    let digit = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    let mut b = [0u8; 16];
    for (i, pair) in hex.chunks(2).enumerate() {
        b[i] = (digit(pair[0]) << 4) | digit(pair[1]);
    }
    swap_guid(&mut b);
    Ok(b)
}

/// Data1-3 between wire order and text order.
fn swap_guid(b: &mut Guid) {
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
}

/// 16 GUID bytes back as "{...}" text, upper case. JS: `codec.js` `guidText`.
pub fn guid_text(bytes: &Guid) -> String {
    let mut b = *bytes;
    swap_guid(&mut b);
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{{{}-{}-{}-{}-{}}}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// A dotted IPv4 address as a u32 in network order, read as a number (0.0.0.0 is 0). JS: `codec.js` `ipToInt`
/// (which parses text; a Rust caller parses with `Ipv4Addr`'s `FromStr`).
pub fn ip_to_int(ip: Ipv4Addr) -> u32 {
    u32::from(ip)
}

/// A u32 in network order as an IPv4 address. JS: `codec.js` `intToIp`.
pub fn int_to_ip(n: u32) -> Ipv4Addr {
    Ipv4Addr::from(n)
}

/// UTF-16LE with its NUL. JS: `codec.js` `utf16z`.
pub fn utf16z(text: &str) -> Vec<u8> {
    let mut out: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    out.extend_from_slice(&[0, 0]);
    out
}

/// A NUL-terminated UTF-16LE string at `at`: the text and the offset past the NUL. Never fails: an unterminated
/// string runs to the end, and its end is the message's length (also when `at` lies past it). Lone surrogates
/// become U+FFFD. JS: `codec.js` `readUtf16z`.
pub fn read_utf16z(bytes: &[u8], at: u64) -> (String, u64) {
    let len = bytes.len() as u64;
    let mut units = Vec::new();
    let mut i = at;
    while i.saturating_add(1) < len {
        let c = u16::from_le_bytes([bytes[i as usize], bytes[i as usize + 1]]);
        if c == 0 {
            return (String::from_utf16_lossy(&units), i + 2);
        }
        units.push(c);
        i += 2;
    }
    (String::from_utf16_lossy(&units), len)
}

/// Little-endian writes onto a message.
trait Put {
    fn u8(&mut self, v: u8) -> &mut Self;
    fn u16(&mut self, v: u16) -> &mut Self;
    fn u32(&mut self, v: u32) -> &mut Self;
    fn raw(&mut self, b: &[u8]) -> &mut Self;
    fn zero(&mut self, n: usize) -> &mut Self;
    fn put32(&mut self, at: usize, v: u32);
}

impl Put for Vec<u8> {
    fn u8(&mut self, v: u8) -> &mut Self {
        self.push(v);
        self
    }
    fn u16(&mut self, v: u16) -> &mut Self {
        self.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn u32(&mut self, v: u32) -> &mut Self {
        self.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn raw(&mut self, b: &[u8]) -> &mut Self {
        self.extend_from_slice(b);
        self
    }
    fn zero(&mut self, n: usize) -> &mut Self {
        self.resize(self.len() + n, 0);
        self
    }
    fn put32(&mut self, at: usize, v: u32) {
        self[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// An address to write into a SOCKADDR_IN: a port and an IPv4 address (0.0.0.0 for "where this came from").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub port: u16,
    pub ip: Ipv4Addr,
}

impl Default for Endpoint {
    /// Port 0 at 0.0.0.0, what `codec.js` writes for a missing address.
    fn default() -> Self {
        Endpoint { port: 0, ip: Ipv4Addr::UNSPECIFIED }
    }
}

/// A SOCKADDR_IN as read (2.2.1): its family (2 for IPv4), port and address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SockAddr {
    pub family: u16,
    pub port: u16,
    pub ip: Ipv4Addr,
}

impl SockAddr {
    /// The port and address, to write back.
    pub fn endpoint(&self) -> Endpoint {
        Endpoint { port: self.port, ip: self.ip }
    }
}

/// A SOCKADDR_IN (2.2.1): family 2, port and address in network order, 8 zero bytes. JS: `codec.js` `writeSockaddr`.
pub fn write_sockaddr(w: &mut Vec<u8>, a: &Endpoint) {
    w.u16(2).raw(&a.port.to_be_bytes()).raw(&a.ip.octets()).zero(8);
}

/// A SOCKADDR_IN at `at`. JS: `codec.js` `readSockaddr`.
pub fn read_sockaddr(bytes: &[u8], at: u64) -> Result<SockAddr, DecodeError> {
    let b = Bytes(bytes);
    Ok(SockAddr {
        family: b.u16(at)?,
        port: b.be16(at.saturating_add(2))?,
        ip: Ipv4Addr::from(b.be32(at.saturating_add(4))?),
    })
}

// ---- Framing ----

/// A message's prefix as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefix {
    /// The whole message's size, prefix included (the low 20 bits).
    pub size: u32,
    /// One of [`token`]'s values.
    pub token: u16,
    /// The sender's TCP listening port, usually at 0.0.0.0.
    pub sockaddr: SockAddr,
}

/// The 20-byte prefix: size and token, then the sender's TCP port at address 0.0.0.0. `total` keeps its low 20
/// bits, `token` its low 12. JS: `codec.js` `prefix`.
pub fn prefix(total: u32, port: u16, token: u16) -> [u8; PREFIX] {
    let mut w = Vec::with_capacity(PREFIX);
    w.u32((u32::from(token & 0xfff) << 20) | (total & 0xfffff));
    write_sockaddr(&mut w, &Endpoint { port, ip: Ipv4Addr::UNSPECIFIED });
    let mut out = [0; PREFIX];
    out.copy_from_slice(&w);
    out
}

/// A message body (from 'play' on, or a player message) framed with the [`token::REMOTE`] prefix. A body of 1 MiB
/// or more wraps the 20-bit size field, as in `codec.js`. JS: `codec.js` `frame`.
pub fn frame(body: &[u8], port: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(PREFIX + body.len());
    out.extend_from_slice(&prefix((PREFIX + body.len()) as u32, port, token::REMOTE));
    out.extend_from_slice(body);
    out
}

/// Read a prefix, or `None` when the bytes do not look like one (too short, an unknown token, a size under 20).
/// JS: `codec.js` `readPrefix`.
pub fn read_prefix(bytes: &[u8]) -> Option<Prefix> {
    if bytes.len() < PREFIX {
        return None;
    }
    let b = Bytes(bytes);
    let mixed = b.u32(0).ok()?;
    let token = (mixed >> 20) as u16;
    let size = mixed & 0xfffff;
    if ![token::REMOTE, token::FORWARD, token::SERVER].contains(&token) || size < PREFIX as u32 {
        return None;
    }
    Some(Prefix { size, token, sockaddr: read_sockaddr(bytes, 4).ok()? })
}

/// Whether a body starts with 'play' (a system message): 8 bytes or more. JS: `codec.js` `isSystem`.
pub fn is_system(body: &[u8]) -> bool {
    body.len() >= 8 && body[0..4] == SIGNATURE.to_le_bytes()
}

/// One UDP datagram split into its prefix and body: a system message carries the prefix with 'play' at offset 20;
/// a datagram without it is a bare player message. A player message that came prefixed is also accepted.
/// JS: `codec.js` `splitDatagram`.
pub fn split_datagram(bytes: &[u8]) -> (Option<Prefix>, &[u8]) {
    if bytes.len() >= PREFIX + 4 {
        if let Some(p) = read_prefix(bytes) {
            if p.size as usize <= bytes.len() && p.sockaddr.family == 2 {
                return (Some(p), &bytes[PREFIX..p.size as usize]);
            }
        }
    }
    (None, bytes)
}

/// Pulls whole messages out of a TCP stream. JS: `codec.js` `createStreamReader`.
#[derive(Clone, Debug)]
pub struct StreamReader {
    buf: Vec<u8>,
    max_size: u32,
}

impl Default for StreamReader {
    fn default() -> Self {
        Self::new(0xfffff)
    }
}

impl StreamReader {
    /// A reader refusing messages over `max_size` bytes (`codec.js` defaults to 0xFFFFF).
    pub fn new(max_size: u32) -> Self {
        StreamReader { buf: Vec::new(), max_size }
    }

    /// Give it a chunk; `on_message` gets each whole message's prefix and body, in order. A broken stream (bad
    /// token or size) is an error after the messages before it were given, and stays broken: the connection should
    /// close. JS: the function `createStreamReader` returns.
    pub fn push(&mut self, chunk: &[u8], mut on_message: impl FnMut(Prefix, &[u8])) -> Result<(), NotDirectPlay> {
        self.buf.extend_from_slice(chunk);
        let mut at = 0;
        let result = loop {
            let rest = &self.buf[at..];
            if rest.len() < PREFIX {
                break Ok(());
            }
            let p = match read_prefix(rest) {
                Some(p) if p.size <= self.max_size => p,
                _ => break Err(NotDirectPlay),
            };
            if rest.len() < p.size as usize {
                break Ok(());
            }
            on_message(p, &rest[PREFIX..p.size as usize]);
            at += p.size as usize;
        };
        self.buf.drain(..at);
        result
    }
}

// ---- Session descriptions and players ----

/// DPSESSIONDESC2 (2.2.5), 80 bytes. Written with size 80 and its two reserved pointers 0 whatever `size` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionDesc {
    pub size: u32,
    pub flags: u32,
    pub instance: Guid,
    pub application: Guid,
    pub max_players: u32,
    pub current_players: u32,
    pub reserved1: u32,
    pub reserved2: u32,
    pub user: [u32; 4],
}

/// DPSESSIONDESC2 onto a message. JS: `codec.js` `writeSessionDesc`.
pub fn write_session_desc(w: &mut Vec<u8>, d: &SessionDesc) {
    w.u32(80).u32(d.flags).raw(&d.instance).raw(&d.application).u32(d.max_players).u32(d.current_players).u32(0).u32(0)
        .u32(d.reserved1).u32(d.reserved2);
    for u in d.user {
        w.u32(u);
    }
}

/// DPSESSIONDESC2 at `at`: the 80 bytes must be there. JS: `codec.js` `readSessionDesc`.
pub fn read_session_desc(bytes: &[u8], at: u64) -> Result<SessionDesc, DecodeError> {
    let b = Bytes(bytes);
    let u = |o: u64| b.u32(at.saturating_add(o));
    Ok(SessionDesc {
        size: u(0)?,
        flags: u(4)?,
        instance: b.get(at.saturating_add(8))?,
        application: b.get(at.saturating_add(24))?,
        max_players: u(40)?,
        current_players: u(44)?,
        reserved1: u(56)?,
        reserved2: u(60)?,
        user: [u(64)?, u(68)?, u(72)?, u(76)?],
    })
}

/// A player to describe in a message: what `codec.js`'s player objects hold. An empty name is left out; addresses
/// default to port 0 at 0.0.0.0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerInfo {
    pub id: u32,
    pub flags: u32,
    pub short_name: String,
    pub long_name: String,
    pub tcp: Endpoint,
    pub udp: Endpoint,
    pub data: Vec<u8>,
    /// `None` is the player's own ID in a packed player and 0 in a super packed one, as in `codec.js`.
    pub system_player_id: Option<u32>,
    /// `None` is [`version::DX9`].
    pub version: Option<u32>,
}

/// The Winsock provider's SP data: the TCP address, then the UDP address (2.2.2). JS: `codec.js` `spData`.
fn sp_data(p: &PlayerInfo) -> Vec<u8> {
    let mut w = Vec::with_capacity(32);
    write_sockaddr(&mut w, &p.tcp);
    write_sockaddr(&mut w, &p.udp);
    w
}

fn name_bytes(name: &str) -> Vec<u8> {
    if name.is_empty() {
        Vec::new()
    } else {
        utf16z(name)
    }
}

/// DPLAYI_PACKEDPLAYER (2.2.2) onto a message. JS: `codec.js` `writePackedPlayer`.
pub fn write_packed_player(w: &mut Vec<u8>, p: &PlayerInfo) {
    let short = name_bytes(&p.short_name);
    let long = name_bytes(&p.long_name);
    let sp = sp_data(p);
    let size = 48 + short.len() + long.len() + sp.len() + p.data.len();
    w.u32(size as u32).u32(p.flags).u32(p.id).u32(short.len() as u32).u32(long.len() as u32).u32(sp.len() as u32)
        .u32(p.data.len() as u32).u32(0).u32(p.system_player_id.unwrap_or(p.id)).u32(48)
        .u32(p.version.unwrap_or(u32::from(version::DX9))).u32(0).raw(&short).raw(&long).raw(&sp).raw(&p.data);
}

/// DPLAYI_PACKEDPLAYER as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedPlayer {
    pub size: u32,
    pub flags: u32,
    pub id: u32,
    pub short_name: String,
    pub long_name: String,
    /// Both addresses, when the SP data is 32 bytes or more.
    pub tcp: Option<SockAddr>,
    pub udp: Option<SockAddr>,
    pub data: Vec<u8>,
    pub system_player_id: u32,
    pub version: u32,
    pub parent_id: u32,
    pub members: Vec<u32>,
    /// Past the player: `at` + the larger of its size and what its fields covered.
    pub end: u64,
}

/// DPLAYI_PACKEDPLAYER at `at`. JS: `codec.js` `readPackedPlayer`.
pub fn read_packed_player(bytes: &[u8], at: u64) -> Result<PackedPlayer, DecodeError> {
    let b = Bytes(bytes);
    let u = |o: u64| b.u32(at.saturating_add(o));
    let (size, flags, id) = (u(0)?, u(4)?, u(8)?);
    let (short_length, long_length, sp_length, data_length) = (u(12)?, u(16)?, u(20)?, u(24)?);
    let (players, system_player_id) = (u(28)?, u(32)?);
    let fixed = match u(36)? {
        0 => 48,
        n => n,
    };
    let (version, parent_id) = (u(40)?, u(44)?);
    let mut p = at + u64::from(fixed);
    let short_name = if short_length != 0 { read_utf16z(bytes, p).0 } else { String::new() };
    p += u64::from(short_length);
    let long_name = if long_length != 0 { read_utf16z(bytes, p).0 } else { String::new() };
    p += u64::from(long_length);
    let (tcp, udp) = if sp_length >= 32 { (Some(read_sockaddr(bytes, p)?), Some(read_sockaddr(bytes, p + 16)?)) } else { (None, None) };
    p += u64::from(sp_length);
    let data = b.slice(p, p + u64::from(data_length));
    p += u64::from(data_length);
    let members = read_ids(&b, p, players)?;
    let end = at + u64::from(size).max(p + 4 * u64::from(players) - at);
    Ok(PackedPlayer {
        size, flags, id, short_name, long_name, tcp, udp, data, system_player_id, version, parent_id, members, end,
    })
}

/// `count` u32 IDs at `at`, all of which must be there.
fn read_ids(b: &Bytes<'_>, at: u64, count: u32) -> Result<Vec<u32>, DecodeError> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if at + 4 * u64::from(count) > b.len() {
        return Err(DecodeError::OutOfBounds);
    }
    (0..u64::from(count)).map(|i| b.u32(at + 4 * i)).collect()
}

/// DPLAYI_SUPERPACKEDPLAYER (2.2.3) onto a message, for players only (no groups or shortcuts). The Winsock
/// provider's 32 bytes of SP data go with a 1-byte length (product note <3>). JS: `codec.js` `writeSuperPackedPlayer`.
pub fn write_super_packed_player(w: &mut Vec<u8>, p: &PlayerInfo) {
    let system = p.flags & player::SYSTEM != 0;
    let mut mask = 0u32;
    if !p.short_name.is_empty() {
        mask |= 0x1;
    }
    if !p.long_name.is_empty() {
        mask |= 0x2;
    }
    mask |= 1 << 2;
    let data_size = match p.data.len() {
        0 => 0,
        n if n < 256 => 1,
        n if n < 65536 => 2,
        _ => 3,
    };
    mask |= data_size << 4;
    let vs = if system { p.version.unwrap_or(u32::from(version::DX9)) } else { p.system_player_id.unwrap_or(0) };
    w.u32(16).u32(p.flags).u32(p.id).u32(mask).u32(vs);
    if !p.short_name.is_empty() {
        w.raw(&utf16z(&p.short_name));
    }
    if !p.long_name.is_empty() {
        w.raw(&utf16z(&p.long_name));
    }
    if !p.data.is_empty() {
        match data_size {
            1 => w.u8(p.data.len() as u8),
            2 => w.u16(p.data.len() as u16),
            _ => w.u32(p.data.len() as u32),
        };
        w.raw(&p.data);
    }
    w.u8(32).raw(&sp_data(p));
}

/// DPLAYI_SUPERPACKEDPLAYER as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuperPackedPlayer {
    pub flags: u32,
    pub id: u32,
    /// A system player's dialect version; `None` for a game player.
    pub version: Option<u32>,
    /// A system player's own ID; a game player's system player.
    pub system_player_id: u32,
    pub short_name: String,
    pub long_name: String,
    pub data: Vec<u8>,
    /// Both addresses, when the SP data is 32 bytes or more.
    pub tcp: Option<SockAddr>,
    pub udp: Option<SockAddr>,
    pub members: Vec<u32>,
    /// A group's parent, when its mask says so.
    pub parent_id: Option<u32>,
    /// Past the record.
    pub end: u64,
}

/// DPLAYI_SUPERPACKEDPLAYER at `at`. JS: `codec.js` `readSuperPackedPlayer`.
pub fn read_super_packed_player(bytes: &[u8], at: u64) -> Result<SuperPackedPlayer, DecodeError> {
    let b = Bytes(bytes);
    let flags = b.u32(at.saturating_add(4))?;
    let id = b.u32(at.saturating_add(8))?;
    let mask = b.u32(at.saturating_add(12))?;
    let vs = b.u32(at.saturating_add(16))?;
    let fixed = match b.u32(at)? {
        0 => 16,
        n => n,
    };
    let mut p = at + u64::from(fixed) + 4;
    let sized = |code: u32, p: &mut u64| -> Result<u32, DecodeError> {
        let v = match code {
            1 => u32::from(b.u8(*p)?),
            2 => u32::from(b.u16(*p)?),
            3 => b.u32(*p)?,
            _ => return Ok(0),
        };
        *p += [0, 1, 2, 4][code as usize];
        Ok(v)
    };
    let system = flags & player::SYSTEM != 0;
    let mut short_name = String::new();
    let mut long_name = String::new();
    if mask & 0x1 != 0 {
        let (text, end) = read_utf16z(bytes, p);
        short_name = text;
        p = end;
    }
    if mask & 0x2 != 0 {
        let (text, end) = read_utf16z(bytes, p);
        long_name = text;
        p = end;
    }
    let data_length = sized((mask >> 4) & 3, &mut p)?;
    let data = b.slice(p, p + u64::from(data_length));
    p += u64::from(data_length);
    let sp_length = sized((mask >> 2) & 3, &mut p)?;
    let (tcp, udp) = if sp_length >= 32 { (Some(read_sockaddr(bytes, p)?), Some(read_sockaddr(bytes, p + 16)?)) } else { (None, None) };
    p += u64::from(sp_length);
    let count = sized((mask >> 6) & 3, &mut p)?;
    let members = read_ids(&b, p, count)?;
    p += 4 * u64::from(count);
    let parent_id = if mask & 0x100 != 0 {
        let v = b.u32(p)?;
        p += 4;
        Some(v)
    } else {
        None
    };
    let shortcuts = sized((mask >> 9) & 3, &mut p)?;
    p += 4 * u64::from(shortcuts);
    Ok(SuperPackedPlayer {
        flags,
        id,
        version: system.then_some(vs),
        system_player_id: if system { id } else { vs },
        short_name,
        long_name,
        data,
        tcp,
        udp,
        members,
        parent_id,
        end: p,
    })
}

// ---- System message bodies ----

/// Message bodies by command: each returns the body from 'play' on, `version` being the dialect in its header.
/// JS: `codec.js` `encode`.
pub mod encode {
    use super::{cmd, utf16z, write_packed_player, write_session_desc, write_sockaddr, write_super_packed_player, Endpoint, Guid,
        PlayerInfo, Put, SessionDesc, SIGNATURE};
    use std::net::Ipv4Addr;

    fn start(command: u16, version: u16) -> Vec<u8> {
        let mut w = Vec::with_capacity(64);
        w.u32(SIGNATURE).u16(command).u16(version);
        w
    }

    /// EnumSessions (2.2.29): `flags` from [`super::enum_flags`], an empty password for none.
    /// JS: `codec.js` `encode.enumSessions`.
    pub fn enum_sessions(application: &Guid, flags: u32, password: &str, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ENUMSESSIONS, version);
        w.raw(application).u32(if password.is_empty() { 0 } else { 32 }).u32(flags);
        if !password.is_empty() {
            w.raw(&utf16z(password));
        }
        w
    }

    /// EnumSessionsReply (2.2.28), the name at offset 92 (none when empty). JS: `codec.js` `encode.enumSessionsReply`.
    pub fn enum_sessions_reply(desc: &SessionDesc, name: &str, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ENUMSESSIONSREPLY, version);
        write_session_desc(&mut w, desc);
        w.u32(if name.is_empty() { 0 } else { 8 + 80 + 4 });
        if !name.is_empty() {
            w.raw(&utf16z(name));
        }
        w
    }

    /// RequestPlayerId (2.2.49). JS: `codec.js` `encode.requestPlayerId`.
    pub fn request_player_id(flags: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::REQUESTPLAYERID, version);
        w.u32(flags);
        w
    }

    /// RequestPlayerReply (2.2.50), the result last. JS: `codec.js` `encode.requestPlayerReply`.
    pub fn request_player_reply(id: u32, result: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::REQUESTPLAYERREPLY, version);
        w.u32(id).zero(24).u32(0).u32(0).u32(result);
        w
    }

    /// AddForwardRequest (2.2.20): the joiner's system player, the password (always written, empty or not) and a
    /// tick. JS: `codec.js` `encode.addForwardRequest`.
    pub fn add_forward_request(to_id: u32, player_id: u32, player: &PlayerInfo, password: &str, tick: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ADDFORWARDREQUEST, version);
        w.u32(to_id).u32(player_id).u32(0).u32(28);
        let pw_at = w.len();
        w.u32(0);
        write_packed_player(&mut w, player);
        let end = w.len() as u32;
        w.put32(pw_at, end);
        w.raw(&utf16z(password)).u32(tick);
        w
    }

    /// AddForward (2.2.19): a new machine, to the others. JS: `codec.js` `encode.addForward`.
    pub fn add_forward(to_id: u32, player_id: u32, player: &PlayerInfo, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ADDFORWARD, version);
        w.u32(to_id).u32(player_id).u32(0).u32(28).u32(0);
        write_packed_player(&mut w, player);
        w
    }

    /// AddForwardAck (2.2.18). JS: `codec.js` `encode.addForwardAck`.
    pub fn add_forward_ack(id: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ADDFORWARDACK, version);
        w.u32(id);
        w
    }

    /// AddForwardReply (2.2.21). JS: `codec.js` `encode.addForwardReply`.
    pub fn add_forward_reply(error: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::ADDFORWARDREPLY, version);
        w.u32(error);
        w
    }

    /// SuperEnumPlayersReply (2.2.53): the session, its name and password (none when empty), every player.
    /// JS: `codec.js` `encode.superEnumPlayersReply`.
    pub fn super_enum_players_reply(desc: &SessionDesc, name: &str, password: &str, players: &[PlayerInfo], version: u16) -> Vec<u8> {
        let mut w = start(cmd::SUPERENUMPLAYERSREPLY, version);
        w.u32(players.len() as u32).u32(0);
        let packed_at = w.len();
        w.u32(0).u32(0).u32(36);
        let name_at = w.len();
        w.u32(0);
        let pw_at = w.len();
        w.u32(0);
        write_session_desc(&mut w, desc);
        if !name.is_empty() {
            let at = w.len() as u32;
            w.put32(name_at, at);
            w.raw(&utf16z(name));
        }
        if !password.is_empty() {
            let at = w.len() as u32;
            w.put32(pw_at, at);
            w.raw(&utf16z(password));
        }
        let at = w.len() as u32;
        w.put32(packed_at, at);
        for p in players {
            write_super_packed_player(&mut w, p);
        }
        w
    }

    fn create(command: u16, player_id: u32, player: &PlayerInfo, version: u16) -> Vec<u8> {
        let mut w = start(command, version);
        w.u32(0).u32(player_id).u32(0).u32(28).u32(0);
        write_packed_player(&mut w, player);
        w.u16(0).u32(0);
        w
    }

    /// CreatePlayer (2.2.22). JS: `codec.js` `encode.createPlayer`.
    pub fn create_player(player_id: u32, player: &PlayerInfo, version: u16) -> Vec<u8> {
        create(cmd::CREATEPLAYER, player_id, player, version)
    }

    /// CreatePlayerVerify (2.2.23), a CreatePlayer under its own command. JS: `codec.js` `encode.createPlayerVerify`.
    pub fn create_player_verify(player_id: u32, player: &PlayerInfo, version: u16) -> Vec<u8> {
        create(cmd::CREATEPLAYERVERIFY, player_id, player, version)
    }

    /// DeletePlayer (2.2.26). JS: `codec.js` `encode.deletePlayer`.
    pub fn delete_player(player_id: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::DELETEPLAYER, version);
        w.u32(0).u32(player_id).u32(0).u32(0).u32(0);
        w
    }

    /// Ping (2.2.46). JS: `codec.js` `encode.ping`.
    pub fn ping(from_id: u32, tick: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::PING, version);
        w.u32(from_id).u32(tick);
        w
    }

    /// PingReply (2.2.47). JS: `codec.js` `encode.pingReply`.
    pub fn ping_reply(from_id: u32, tick: u32, version: u16) -> Vec<u8> {
        let mut w = start(cmd::PINGREPLY, version);
        w.u32(from_id).u32(tick);
        w
    }

    /// YouAreDead (2.2.59). JS: `codec.js` `encode.youAreDead`.
    pub fn you_are_dead(version: u16) -> Vec<u8> {
        start(cmd::YOUAREDEAD, version)
    }

    /// The flags `codec.js` `encode.iAmNameServer` defaults to: system, name server, in a group.
    pub const NAMESERVER_FLAGS: u32 = super::player::SYSTEM | super::player::NAMESERVER | super::player::INGROUP;

    /// IAmNameServer (2.2.40): the new host and its two ports at 0.0.0.0 (`flags` usually [`NAMESERVER_FLAGS`]).
    /// JS: `codec.js` `encode.iAmNameServer`.
    pub fn i_am_name_server(to_id: u32, host_id: u32, flags: u32, tcp_port: u16, udp_port: u16, version: u16) -> Vec<u8> {
        let mut w = start(cmd::IAMNAMESERVER, version);
        w.u32(to_id).u32(host_id).u32(flags).u32(32);
        write_sockaddr(&mut w, &Endpoint { port: tcp_port, ip: Ipv4Addr::UNSPECIFIED });
        write_sockaddr(&mut w, &Endpoint { port: udp_port, ip: Ipv4Addr::UNSPECIFIED });
        w
    }

    /// PlayerWrapper (2.2.48): a player message that would read as a system one. JS: `codec.js` `encode.playerWrapper`.
    pub fn player_wrapper(message: &[u8], version: u16) -> Vec<u8> {
        let mut w = start(cmd::PLAYERWRAPPER, version);
        w.raw(message);
        w
    }
}

/// A player (game) message body: idFrom, idTo, the bytes; wrapped when the bytes would be taken for 'play'
/// (3.1.4.16.2). JS: `codec.js` `playerMessage`.
pub fn player_message(from: u32, to: u32, payload: &[u8], version: u16) -> Vec<u8> {
    let mut body = Vec::with_capacity(8 + payload.len());
    body.u32(from).u32(to).raw(payload);
    if is_system(&body) {
        return encode::player_wrapper(&body, version);
    }
    body
}

/// A player message read. JS: what `codec.js` `decodePlayerMessage` returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerMessage<'a> {
    pub from: u32,
    pub to: u32,
    pub payload: &'a [u8],
}

/// A player message body read: 8 bytes or more. JS: `codec.js` `decodePlayerMessage`.
pub fn decode_player_message(body: &[u8]) -> Result<PlayerMessage<'_>, DecodeError> {
    if body.len() < 8 {
        return Err(DecodeError::TooShort);
    }
    let b = Bytes(body);
    Ok(PlayerMessage { from: b.u32(0)?, to: b.u32(4)?, payload: &body[8..] })
}

/// A system message read: its command, dialect version and fields. JS: what `codec.js` `decodeSystem` returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemMessage {
    pub cmd: u16,
    pub version: u16,
    pub body: SystemBody,
}

/// The fields `decodeSystem` reads, by command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemBody {
    /// ENUMSESSIONS.
    EnumSessions { application: Guid, flags: u32, password: String },
    /// ENUMSESSIONSREPLY.
    EnumSessionsReply { desc: SessionDesc, name: String },
    /// REQUESTPLAYERID and REQUESTGROUPID.
    RequestId { flags: u32 },
    /// REQUESTPLAYERREPLY.
    RequestPlayerReply { id: u32, result: u32 },
    /// ADDFORWARDREQUEST, ADDFORWARD, CREATEPLAYER and CREATEPLAYERVERIFY. `password` and `tick` only for an
    /// ADDFORWARDREQUEST with a password offset (tick 0 when it runs past the end).
    NewPlayer { to_id: u32, player_id: u32, group_id: u32, player: PackedPlayer, password: Option<String>, tick: Option<u32> },
    /// ADDFORWARDACK.
    AddForwardAck { id: u32 },
    /// ADDFORWARDREPLY.
    AddForwardReply { error: u32 },
    /// SUPERENUMPLAYERSREPLY. Shortcuts are read past, not kept.
    SuperEnumPlayersReply { desc: SessionDesc, name: String, password: String, players: Vec<SuperPackedPlayer>, groups: Vec<SuperPackedPlayer> },
    /// DELETEPLAYER.
    DeletePlayer { player_id: u32 },
    /// PING and PINGREPLY.
    Ping { from_id: u32, tick: u32 },
    /// IAMNAMESERVER: both addresses when its SP data is 32 bytes or more.
    IAmNameServer { to_id: u32, host_id: u32, flags: u32, tcp: Option<SockAddr>, udp: Option<SockAddr> },
    /// PLAYERWRAPPER: the player message inside.
    PlayerWrapper { message: Vec<u8> },
    /// SESSIONDESCCHANGED.
    SessionDescChanged { desc: SessionDesc, name: String },
    /// Any other command: only its number and version are read.
    Other,
}

/// A NUL-terminated string at an offset, none at offset 0.
fn text_at(body: &[u8], offset: u32) -> String {
    if offset == 0 {
        String::new()
    } else {
        read_utf16z(body, u64::from(offset)).0
    }
}

/// A system message body (from 'play' on) read. Malformed messages are errors, and are to be ignored (3).
/// JS: `codec.js` `decodeSystem`.
pub fn decode_system(body: &[u8]) -> Result<SystemMessage, DecodeError> {
    let b = Bytes(body);
    if b.u32(0)? != SIGNATURE {
        return Err(DecodeError::NoSignature);
    }
    let command = b.u16(4)?;
    let version = b.u16(6)?;
    let u = |o: u64| b.u32(8 + o);
    let out = match command {
        cmd::ENUMSESSIONS => {
            let application = b.get(8)?;
            let pw_offset = u(16)?;
            let flags = u(20)?;
            SystemBody::EnumSessions { application, flags, password: text_at(body, pw_offset) }
        }
        cmd::ENUMSESSIONSREPLY => {
            let desc = read_session_desc(body, 8)?;
            let name_offset = b.u32(88)?;
            SystemBody::EnumSessionsReply { desc, name: text_at(body, name_offset) }
        }
        cmd::REQUESTPLAYERID | cmd::REQUESTGROUPID => SystemBody::RequestId { flags: u(0)? },
        cmd::REQUESTPLAYERREPLY => SystemBody::RequestPlayerReply { id: u(0)?, result: u(36)? },
        cmd::ADDFORWARDREQUEST | cmd::ADDFORWARD | cmd::CREATEPLAYER | cmd::CREATEPLAYERVERIFY => {
            let (to_id, player_id, group_id) = (u(0)?, u(4)?, u(8)?);
            let create_offset = match u(12)? {
                0 => 28,
                n => n,
            };
            let pw_offset = u(16)?;
            let player = read_packed_player(body, u64::from(create_offset))?;
            let (password, tick) = if command == cmd::ADDFORWARDREQUEST && pw_offset != 0 {
                let (text, end) = read_utf16z(body, u64::from(pw_offset));
                let tick = if end + 4 <= b.len() { b.u32(end)? } else { 0 };
                (Some(text), Some(tick))
            } else {
                (None, None)
            };
            SystemBody::NewPlayer { to_id, player_id, group_id, player, password, tick }
        }
        cmd::ADDFORWARDACK => SystemBody::AddForwardAck { id: u(0)? },
        cmd::ADDFORWARDREPLY => SystemBody::AddForwardReply { error: u(0)? },
        cmd::SUPERENUMPLAYERSREPLY => {
            let (players, groups, packed, shortcuts) = (u(0)?, u(4)?, u(8)?, u(12)?);
            let (desc_offset, name_offset, pw_offset) = (u(16)?, u(20)?, u(24)?);
            let desc = read_session_desc(body, u64::from(if desc_offset == 0 { 36 } else { desc_offset }))?;
            let name = text_at(body, name_offset);
            let password = text_at(body, pw_offset);
            let total = u64::from(players) + u64::from(groups) + u64::from(shortcuts);
            let (mut list, mut group_list) = (Vec::new(), Vec::new());
            let mut p = u64::from(packed);
            let mut i = 0u64;
            while i < total && p < b.len() {
                let sp = read_super_packed_player(body, p)?;
                p = sp.end;
                if i < u64::from(players) {
                    list.push(sp);
                } else if i < u64::from(players) + u64::from(groups) {
                    group_list.push(sp);
                }
                i += 1;
            }
            SystemBody::SuperEnumPlayersReply { desc, name, password, players: list, groups: group_list }
        }
        cmd::DELETEPLAYER => SystemBody::DeletePlayer { player_id: u(4)? },
        cmd::PING | cmd::PINGREPLY => SystemBody::Ping { from_id: u(0)?, tick: u(4)? },
        cmd::IAMNAMESERVER => {
            let (to_id, host_id, flags) = (u(0)?, u(4)?, u(8)?);
            let (tcp, udp) = if u(12)? >= 32 { (Some(read_sockaddr(body, 24)?), Some(read_sockaddr(body, 40)?)) } else { (None, None) };
            SystemBody::IAmNameServer { to_id, host_id, flags, tcp, udp }
        }
        cmd::PLAYERWRAPPER => SystemBody::PlayerWrapper { message: body[8..].to_vec() },
        cmd::SESSIONDESCCHANGED => {
            let name_offset = u(4)?;
            let desc = read_session_desc(body, 20)?;
            SystemBody::SessionDescChanged { desc, name: text_at(body, name_offset) }
        }
        _ => SystemBody::Other,
    };
    Ok(SystemMessage { cmd: command, version, body: out })
}

/// Player IDs as a host hands them out (3.2.5.4): the low 16 bits an index no live ID uses, the high 16 bits a
/// counter that goes up with every ID, the whole XORed with the session's Reserved1. JS: `codec.js` `createIdAllocator`.
#[derive(Clone, Debug)]
pub struct IdAllocator {
    /// The session's Reserved1.
    pub key: u32,
    counter: u32,
    used: BTreeSet<u32>,
}

impl IdAllocator {
    /// An allocator whose counter starts after `start` (its low 16 bits).
    pub fn new(key: u32, start: u32) -> Self {
        IdAllocator { key, counter: start & 0xffff, used: BTreeSet::new() }
    }

    /// The next ID. JS: `next`.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        let mut index = 0u32;
        while self.used.contains(&index) {
            index += 1;
        }
        self.used.insert(index);
        self.counter = (self.counter + 1) & 0xffff;
        ((self.counter << 16) | index) ^ self.key
    }

    /// An ID no longer live: its index may be used again. JS: `release`.
    pub fn release(&mut self, id: u32) {
        self.used.remove(&((id ^ self.key) & 0xffff));
    }

    /// Mark an ID handed out by an earlier host as taken (after a host migration). JS: `claim`.
    pub fn claim(&mut self, id: u32) {
        self.used.insert((id ^ self.key) & 0xffff);
    }
}
