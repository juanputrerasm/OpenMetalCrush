//! Monster Truck Madness 2's own network packets, as retail 2.00.42 sends them inside DirectPlay player messages
//! (OpenMTM2 docs/MONSTER_EXE_ANALYSIS.md 14.2), and the Community Patch 3 and 4 layouts (docs/CP4_EXE_ANALYSIS.md 9).
//! Ports OpenMTM2 `src/net/vendor/mtmnet/mtm2-packets.js`, generated from OpenMTM2 Server 0.4.5
//! `protocol/mtm2-packets.js` (the same code; only the vendored copy's first line, the generated-from note, differs).
//!
//! Every packet starts with a 12-byte header: u8 type, 3 bytes of padding (sent as zero), u32 0, u32 the sender's DPID.
//! The payload starts at +0xC. Little-endian, IEEE floats, ANSI strings NUL-terminated in fixed fields, packed.
//!
//! The JavaScript gives a packet as a loose object (`{ type, kind, sender, ...fields }`); here it is [`Packet`], one
//! variant a kind, whose serde form is that object's (`kind` the tag, the fields camelCase), so the fixtures exported
//! from the JavaScript read straight into it. A field the JavaScript would mask to its width (a u8 given 300) is typed
//! here, so the caller narrows it.
//!
//! Profiles: which layout a peer uses follows from the version it announces in its player info (0x03 at +0x3A, the
//! same in every profile). A Community Patch version is `(build << 8) | rev` and names exactly that build's layouts,
//! with nothing negotiated, so [`known_version`] says whether we can read a peer at all.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Monster Truck Madness 2's DirectPlay application GUID (`MTM2_APPLICATION`, MONSTER_EXE_ANALYSIS.md 14.1).
pub const MTM2_APPLICATION: &str = "{6CD1C6E0-96FB-11D1-A268-00A024F2C995}";

/// The version every machine announces in its player info (0x03, `MTM2_NET_VERSION`); 2.00.42 sends 0x0201.
pub const MTM2_NET_VERSION: u16 = 0x0201;
/// Community Patch 3 (2.0.52.0), `CP3_NET_VERSION`. A version is `(build << 8) | revision`, a layout id.
pub const CP3_NET_VERSION: u16 = 0x3400;
/// CP4 2.0.52.6 (`CP4_NET_VERSION`), beta 0.55 and its hotfixes: the same packets as 2.0.52.4.
pub const CP4_NET_VERSION: u16 = 0x3406;
/// CP4 2.0.52.4 (`CP4_054_NET_VERSION`), beta 0.54, which adds packets 0x2a and 0x2b; still read.
pub const CP4_054_NET_VERSION: u16 = 0x3404;
/// CP4 beta 0.52's layout id (`CP4_BETA_NET_VERSION`): 2.0.52.4's packets but 0x2a and 0x2b, read with CP4's profile.
pub const CP4_BETA_NET_VERSION: u16 = 0x3402;
/// The first Community Patch version (`CP_FIRST_VERSION`): build 52 (0x34), rev 0. From here up a version names a
/// patch build's own layouts.
pub const CP_FIRST_VERSION: u16 = 0x3400;

/// A C multi-character constant as the game sends it, u32 LE (`fourCC`): `'rslt'` is 0x72736c74.
pub const fn four_cc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}
/// The start barrier code (`BARRIER.SYNC`, packet 0x15).
pub const BARRIER_SYNC: u32 = four_cc(b"sync");
/// The results barrier code (`BARRIER.RESULTS`, packet 0x15 and the 0x18 results).
pub const BARRIER_RESULTS: u32 = four_cc(b"rslt");

/// Race exit code sent with 0x0e when the host cancels (`EXIT_CANCELLED`).
pub const EXIT_CANCELLED: u32 = 9;

/// Skill levels (`SKILL`, packets 0x03 and 0x10).
pub const SKILL_ROOKIE: u32 = 0;
pub const SKILL_INTERMEDIATE: u32 = 1;
pub const SKILL_PROFESSIONAL: u32 = 2;

/// The header every packet starts with, in bytes.
pub const HEADER: usize = 12;
/// The voice radio packet (`RADIO`): variable length (20 bytes and its data) and not decoded.
pub const RADIO: u8 = 0x89;
const RADIO_MIN: usize = 20;

/// CP4's 0x02 carries at most this many older poses; its receiver drops a packet that claims more (`CP4_MAX_POSES`).
pub const CP4_MAX_POSES: usize = 2;
/// CP3 and CP4 count the sender tick at 25 Hz: 0xa3d / 65536 s a tick (`CP_TICK_S`).
pub const CP_TICK_S: f64 = 0xa3d as f64 / 65536.0;

/// The packets DirectPlay must deliver guaranteed (`GUARANTEED`, sent with DPSEND_GUARANTEED by the game).
pub const GUARANTEED: [u8; 11] = [0x03, 0x11, 0x12, 0x14, 0x15, 0x16, 0x18, 0x1b, 0x21, 0x23, 0x24];
/// CP4 also sends these reliably: 0x28 (0x29 with it so a release cannot be lost), 0x2a and 0x2b.
const CP4_GUARANTEED: [u8; 4] = [0x28, 0x29, 0x2a, 0x2b];

/// One packet type's layout in a profile: its type, name, wire size, and whether a longer packet is taken too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketDef {
    pub ty: u8,
    pub name: &'static str,
    pub size: usize,
    /// The receiver reads only the first `size` bytes, so a longer packet is taken (`atLeast`, 0x2a).
    pub at_least: bool,
}

const fn def(ty: u8, name: &'static str, size: usize) -> PacketDef {
    PacketDef { ty, name, size, at_least: false }
}

/// Retail's packets (`PACKETS`), by type.
const RETAIL_DEFS: [PacketDef; 39] = [
    def(0x01, "ready0", 16),
    def(0x02, "state", 61),
    def(0x03, "info", 92),
    def(0x06, "ridicule", 16),
    def(0x0b, "split", 24),
    def(0x0d, "quick", 56),
    def(0x0e, "exit", 16),
    def(0x0f, "truck", 32),
    def(0x10, "skill", 16),
    def(0x11, "location", 16),
    def(0x12, "track", 112),
    def(0x13, "ready", 16),
    def(0x14, "start", 36),
    def(0x15, "barrier", 16),
    def(0x16, "laps", 16),
    def(0x17, "positions", 120),
    def(0x18, "result", 32),
    def(0x19, "go", 16),
    def(0x1a, "noTrack", 92),
    def(0x1b, "weather", 16),
    def(0x1c, "gone", 12),
    def(0x1d, "horn", 16),
    def(0x1e, "yeehaw", 16),
    def(0x1f, "lights", 20),
    def(0x20, "damage", 20),
    def(0x21, "teamPlay", 16),
    def(0x22, "newTeam", 48),
    def(0x23, "joinTeam", 16),
    def(0x24, "kick", 12),
    def(0x25, "checksum", 116),
    def(0x80, "chat", 96),
    // The net layer (0x456740).
    def(0x81, "addPlayer", 96),
    def(0x82, "activatePlayer", 100),
    def(0x83, "removePlayer", 16),
    def(0x84, "ping", 16),
    def(0x85, "pong", 16),
    def(0x86, "rename", 96),
    def(0x87, "slot", 20),
    def(0x88, "host", 16),
];
/// Retail's 0x8a (`listState`), kept apart so the table above stays in type order up to 0x88.
const LIST_STATE: PacketDef = def(0x8a, "listState", 16);
/// Community Patch 3's changes (`CP3_PACKETS`): 0x02 grows to 65 bytes; 0x26 and 0x27 are new.
const CP3_DEFS: [PacketDef; 3] = [def(0x02, "state", 65), def(0x26, "progress", 24), def(0x27, "collision", 44)];
/// CP4's changes (`CP4_PACKETS`): 0x02 is 116 bytes, 0x14 carries a raceId, CP3's 0x26 and 0x27, 0x28 to 0x2b.
const CP4_DEFS: [PacketDef; 8] = [
    def(0x02, "state", 116),
    def(0x14, "start", 40),
    def(0x26, "progress", 24),
    def(0x27, "collision", 44),
    def(0x28, "raceLoaded", 16),
    def(0x29, "raceRelease", 16),
    PacketDef { ty: 0x2a, name: "originalPhysics", size: 14, at_least: true },
    def(0x2b, "parallelPenalty", 20),
];

/// The packet layouts by game version (`PROFILES`): retail's, Community Patch 3's and CP4's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Profile {
    #[default]
    Retail,
    Cp3,
    Cp4,
}

impl Profile {
    pub const ALL: [Profile; 3] = [Profile::Retail, Profile::Cp3, Profile::Cp4];

    /// The profile's name (`profile.name`): "retail", "cp3", "cp4".
    pub fn name(self) -> &'static str {
        match self {
            Profile::Retail => "retail",
            Profile::Cp3 => "cp3",
            Profile::Cp4 => "cp4",
        }
    }

    /// A profile from its name (`resolveProfile`), `None` when there is none of that name.
    pub fn from_name(name: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name() == name)
    }

    /// The version the profile is named for (`profile.version`).
    pub fn version(self) -> u16 {
        match self {
            Profile::Retail => MTM2_NET_VERSION,
            Profile::Cp3 => CP3_NET_VERSION,
            Profile::Cp4 => CP4_NET_VERSION,
        }
    }

    /// The layout of a packet type in this profile (`profile.byType.get`), `None` when the profile has no such type.
    pub fn def(self, ty: u8) -> Option<PacketDef> {
        let patch: &[PacketDef] = match self {
            Profile::Retail => &[],
            Profile::Cp3 => &CP3_DEFS,
            Profile::Cp4 => &CP4_DEFS,
        };
        patch.iter().chain(RETAIL_DEFS.iter()).chain([LIST_STATE].iter()).find(|d| d.ty == ty).copied()
    }

    /// The wire size of a packet type in this profile (`packetSize`), `None` when unknown.
    pub fn packet_size(self, ty: u8) -> Option<usize> {
        self.def(ty).map(|d| d.size)
    }

    /// Whether the type goes guaranteed in this profile (`profile.guaranteed`).
    pub fn is_guaranteed(self, ty: u8) -> bool {
        GUARANTEED.contains(&ty) || (self == Profile::Cp4 && CP4_GUARANTEED.contains(&ty))
    }

    /// Every packet type of the profile, in type order.
    pub fn defs(self) -> impl Iterator<Item = PacketDef> {
        (0..=255u8).filter_map(move |t| self.def(t))
    }

    /// Whether 0x02 carries the CP sender tick (CP3 and CP4).
    fn has_tick(self) -> bool {
        self != Profile::Retail
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The profile for a version from a player's 0x03 (`profileForVersion`): CP3's or CP4's exactly, anything else retail's.
pub fn profile_for_version(version: u16) -> Profile {
    match version {
        CP4_NET_VERSION | CP4_054_NET_VERSION | CP4_BETA_NET_VERSION => Profile::Cp4,
        CP3_NET_VERSION => Profile::Cp3,
        _ => Profile::Retail,
    }
}

/// Whether a player's 0x03 version is one we have the layouts for (`knownVersion`): retail's (anything below
/// [`CP_FIRST_VERSION`], which all share 2.00.42's packets), or CP3's or CP4's exactly.
pub fn known_version(version: u16) -> bool {
    version < CP_FIRST_VERSION || matches!(version, CP3_NET_VERSION | CP4_NET_VERSION | CP4_054_NET_VERSION | CP4_BETA_NET_VERSION)
}

/// The type of a packet kind by its name (`TYPES`), in any profile.
pub fn type_of(kind: &str) -> Option<u8> {
    Profile::Cp4.def_by_name(kind).or_else(|| Profile::Retail.def_by_name(kind)).map(|d| d.ty)
}

impl Profile {
    fn def_by_name(self, name: &str) -> Option<PacketDef> {
        self.defs().find(|d| d.name == name)
    }
}

/// The truck state, 0x02 (`STATE_FIELDS` and the CP3 and CP4 additions). Retail codes the angles and steering as
/// byte values carried in floats; CP3 and CP4 send radians and add `tick`; CP4 adds up to two older poses.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatePacket {
    pub pos: [f32; 3],
    pub bvel: [f32; 3],
    pub theta: f32,
    pub phi: f32,
    pub psi: f32,
    pub steer: f32,
    pub throttle: u8,
    pub brake: u8,
    pub gear: u8,
    pub auto_shift: u8,
    pub vehicle: u8,
    /// Unaligned at +0x39.
    pub score: f32,
    /// The sender's 25 Hz tick at +0x3D (CP3, CP4); `None` as retail decodes it. Written as 0 when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u32>,
    /// CP4's older poses (+0x41 on); `None` as retail and CP3 decode it. Written as zeros when `None`.
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    pub poses: Option<OlderPoses>,
}

/// CP4's older poses in 0x02, as the wire holds them: the count, then two slots, each `ages[i]` ticks before `tick`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct OlderPoses {
    #[serde(rename = "poseCount")]
    pub count: u8,
    #[serde(rename = "poseAges")]
    pub ages: [u8; 2],
    #[serde(rename = "posePos")]
    pub pos: [[f32; 3]; 2],
    #[serde(rename = "poseTheta")]
    pub theta: [f32; 2],
    #[serde(rename = "posePhi")]
    pub phi: [f32; 2],
    #[serde(rename = "posePsi")]
    pub psi: [f32; 2],
}

/// Player info, 0x03. Its layout is the same in every profile, so it can be read before the profile is known.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct InfoPacket {
    pub truck: String,
    pub unknown1: i16,
    pub unknown2: i16,
    pub status: u8,
    /// At +0x3A: the profile follows from it ([`profile_for_version`]).
    pub version: u16,
    pub location: u32,
    pub skill: u32,
    pub setup: [u32; 5],
    pub team: u32,
}

/// One MTM2 packet's fields, by kind (the `PACKETS`, `CP3_PACKETS` and `CP4_PACKETS` tables). The serde form is the
/// JavaScript's decoded object without `type` and `sender`: `{ "kind": "split", "truck": 1, "next": 2, "split": 3.5 }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Packet {
    /// 0x01.
    Ready0 { ready: u8 },
    /// 0x02: 61 bytes retail, 65 CP3, 116 CP4.
    State(StatePacket),
    /// 0x03.
    Info(InfoPacket),
    /// 0x06.
    Ridicule { n: u32 },
    /// 0x0b.
    Split { truck: u32, next: u32, split: f32 },
    /// 0x0d: 44 characters.
    Quick { text: String },
    /// 0x0e: [`EXIT_CANCELLED`] when the host cancels.
    Exit { code: u32 },
    /// 0x0f: 20 characters.
    Truck { truck: String },
    /// 0x10.
    Skill { skill: u32 },
    /// 0x11.
    Location { location: u32 },
    /// 0x12: the SIT (20) and the track's name (80).
    Track { sit: String, name: String },
    /// 0x13.
    Ready { ready: u8 },
    /// 0x14: 36 bytes; CP4's 40 add `race_id` at +0x24 (`None` as retail and CP3 decode it, written as 0).
    Start {
        sit: String,
        laps: i16,
        weather: i16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        race_id: Option<u32>,
    },
    /// 0x15: [`BARRIER_SYNC`] or [`BARRIER_RESULTS`].
    Barrier { code: u32 },
    /// 0x16.
    Laps { laps: i16 },
    /// 0x17: nine start points.
    Positions { positions: [[f32; 3]; 9] },
    /// 0x18.
    #[serde(rename = "result")]
    RaceResult { code: u32, laps_led: u32, laps: u32, total: f32, best: f32 },
    /// 0x19.
    Go { zero: u32 },
    /// 0x1a: 80 characters.
    NoTrack { name: String },
    /// 0x1b.
    Weather { weather: i32 },
    /// 0x1c.
    Gone,
    /// 0x1d.
    Horn { truck: i32 },
    /// 0x1e.
    Yeehaw { truck: i32 },
    /// 0x1f.
    Lights { vehicle: u32, lamps: u32 },
    /// 0x20.
    Damage { vehicle: u32, code: u32 },
    /// 0x21.
    TeamPlay { on: u8 },
    /// 0x22: 32 characters.
    NewTeam { name: String, team: u32 },
    /// 0x23.
    JoinTeam { team: u32 },
    /// 0x24.
    Kick,
    /// 0x25: the track checksum ([`crate::track_crc`]).
    Checksum { sit: String, name: String, crc: u32 },
    /// 0x26 (CP3, CP4): the owner's race progress; `total` applied when > 0.
    Progress { truck: u32, segments: u32, total: f32 },
    /// 0x27 (CP3, CP4): a hit on another machine's truck, source vehicle 0 to 9, linear and angular impulse.
    Collision { target: u32, source: u32, linear: [f32; 3], angular: [f32; 3] },
    /// 0x28 (CP4): the post-load barrier.
    RaceLoaded { race_id: u32 },
    /// 0x29 (CP4).
    RaceRelease { race_id: u32 },
    /// 0x2a (CP4 2.0.52.4): the host's Original Physics, 0 off, 1 on. A longer packet is taken.
    OriginalPhysics { value: i16 },
    /// 0x2b (CP4 2.0.52.4): a Parallel race's wall penalty, the truck (0x26's numbering) and its total in ms.
    ParallelPenalty { truck: i32, total_ms: u32 },
    /// 0x80: 82 characters.
    Chat { flag: u8, private: u8, text: String },
    /// 0x81.
    AddPlayer { name: String, dpid: u32 },
    /// 0x82.
    ActivatePlayer { name: String, dpid: u32, flag: u8 },
    /// 0x83.
    RemovePlayer { dpid: u32 },
    /// 0x84: [`ping_time`].
    Ping { time: u32 },
    /// 0x85: the ping's time echoed.
    Pong { time: u32 },
    /// 0x86.
    Rename { dpid: u32, name: String },
    /// 0x87.
    Slot { dpid: u32, slot: u16 },
    /// 0x88.
    Host { dpid: u32 },
    /// 0x8a.
    ListState { a: u8, b: u8, c: u8 },
}

impl Packet {
    /// The packet's type byte.
    pub fn ty(&self) -> u8 {
        match self {
            Packet::Ready0 { .. } => 0x01,
            Packet::State(_) => 0x02,
            Packet::Info(_) => 0x03,
            Packet::Ridicule { .. } => 0x06,
            Packet::Split { .. } => 0x0b,
            Packet::Quick { .. } => 0x0d,
            Packet::Exit { .. } => 0x0e,
            Packet::Truck { .. } => 0x0f,
            Packet::Skill { .. } => 0x10,
            Packet::Location { .. } => 0x11,
            Packet::Track { .. } => 0x12,
            Packet::Ready { .. } => 0x13,
            Packet::Start { .. } => 0x14,
            Packet::Barrier { .. } => 0x15,
            Packet::Laps { .. } => 0x16,
            Packet::Positions { .. } => 0x17,
            Packet::RaceResult { .. } => 0x18,
            Packet::Go { .. } => 0x19,
            Packet::NoTrack { .. } => 0x1a,
            Packet::Weather { .. } => 0x1b,
            Packet::Gone => 0x1c,
            Packet::Horn { .. } => 0x1d,
            Packet::Yeehaw { .. } => 0x1e,
            Packet::Lights { .. } => 0x1f,
            Packet::Damage { .. } => 0x20,
            Packet::TeamPlay { .. } => 0x21,
            Packet::NewTeam { .. } => 0x22,
            Packet::JoinTeam { .. } => 0x23,
            Packet::Kick => 0x24,
            Packet::Checksum { .. } => 0x25,
            Packet::Progress { .. } => 0x26,
            Packet::Collision { .. } => 0x27,
            Packet::RaceLoaded { .. } => 0x28,
            Packet::RaceRelease { .. } => 0x29,
            Packet::OriginalPhysics { .. } => 0x2a,
            Packet::ParallelPenalty { .. } => 0x2b,
            Packet::Chat { .. } => 0x80,
            Packet::AddPlayer { .. } => 0x81,
            Packet::ActivatePlayer { .. } => 0x82,
            Packet::RemovePlayer { .. } => 0x83,
            Packet::Ping { .. } => 0x84,
            Packet::Pong { .. } => 0x85,
            Packet::Rename { .. } => 0x86,
            Packet::Slot { .. } => 0x87,
            Packet::Host { .. } => 0x88,
            Packet::ListState { .. } => 0x8a,
        }
    }

    /// The packet's name (`kind`), as the JavaScript and the serde form call it.
    pub fn kind(&self) -> &'static str {
        Profile::Cp4.def(self.ty()).or_else(|| Profile::Retail.def(self.ty())).map_or("", |d| d.name)
    }

    /// A packet of a type with every field zero, as `encodePacket(type)` with no fields gives it, or `None` when the
    /// profile has no such type.
    pub fn zeroed(ty: u8, profile: Profile) -> Option<Packet> {
        let size = profile.packet_size(ty)?;
        let mut bytes = vec![0; size];
        bytes[0] = ty;
        decode_packet(&bytes, profile).ok()?.packet.ok()
    }

    /// The packet's bytes in a profile (`encodePacket`); see [`encode_packet`].
    pub fn encode(&self, sender: u32, profile: Profile) -> Result<Vec<u8>, EncodeError> {
        encode_packet(self, sender, profile)
    }
}

/// Why a packet could not be encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The profile has no packet of this kind (CP3's 0x26 in retail, CP4's 0x28 in CP3).
    NotInProfile { kind: &'static str, profile: Profile },
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EncodeError::NotInProfile { kind, profile } => write!(f, "Unknown MTM2 packet {kind} in the {profile} profile"),
        }
    }
}

impl std::error::Error for EncodeError {}

/// Little-endian writes at offsets into a packet.
struct Writer<'a>(&'a mut [u8]);

impl Writer<'_> {
    fn put(&mut self, at: usize, b: &[u8]) {
        self.0[at..at + b.len()].copy_from_slice(b);
    }
    fn u8(&mut self, at: usize, v: u8) {
        self.0[at] = v;
    }
    fn u16(&mut self, at: usize, v: u16) {
        self.put(at, &v.to_le_bytes());
    }
    fn i16(&mut self, at: usize, v: i16) {
        self.put(at, &v.to_le_bytes());
    }
    fn u32(&mut self, at: usize, v: u32) {
        self.put(at, &v.to_le_bytes());
    }
    fn i32(&mut self, at: usize, v: i32) {
        self.put(at, &v.to_le_bytes());
    }
    fn f32(&mut self, at: usize, v: f32) {
        self.put(at, &v.to_le_bytes());
    }
    fn f32s(&mut self, at: usize, v: &[f32]) {
        for (k, x) in v.iter().enumerate() {
            self.f32(at + 4 * k, *x);
        }
    }
    /// A fixed ANSI field (`writeString`): each UTF-16 unit's low byte, cut to leave room for the NUL, zero-padded.
    fn text(&mut self, at: usize, len: usize, s: &str) {
        let mut units = s.encode_utf16();
        for i in 0..len {
            let c = if i + 1 < len { units.next().map_or(0, |u| (u & 0xff) as u8) } else { 0 };
            self.0[at + i] = c;
        }
    }
}

/// Little-endian reads at offsets from a packet.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn get<const N: usize>(&self, at: usize) -> [u8; N] {
        self.0[at..at + N].try_into().expect("in the layout")
    }
    fn u8(&self, at: usize) -> u8 {
        self.0[at]
    }
    fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.get(at))
    }
    fn i16(&self, at: usize) -> i16 {
        i16::from_le_bytes(self.get(at))
    }
    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.get(at))
    }
    fn i32(&self, at: usize) -> i32 {
        i32::from_le_bytes(self.get(at))
    }
    fn f32(&self, at: usize) -> f32 {
        f32::from_le_bytes(self.get(at))
    }
    fn f32s<const N: usize>(&self, at: usize) -> [f32; N] {
        std::array::from_fn(|k| self.f32(at + 4 * k))
    }
    /// A fixed ANSI field (`readString`): its bytes up to the first NUL, each as the character of that code.
    fn text(&self, at: usize, len: usize) -> String {
        self.0[at..at + len].iter().take_while(|&&c| c != 0).map(|&c| char::from(c)).collect()
    }
}

/// The bytes of a packet in a profile (`encodePacket`): the header with `sender`'s DPID, then the fields at their
/// offsets. Fields the profile's layout lacks (a `tick` in retail) are not written; a profile field given as `None`
/// is written as zero, as the JavaScript writes a missing field.
pub fn encode_packet(packet: &Packet, sender: u32, profile: Profile) -> Result<Vec<u8>, EncodeError> {
    let ty = packet.ty();
    let def = profile.def(ty).ok_or(EncodeError::NotInProfile { kind: packet.kind(), profile })?;
    let mut bytes = vec![0u8; def.size];
    let mut w = Writer(&mut bytes);
    w.u8(0, ty);
    w.u32(4, 0);
    w.u32(8, sender);
    match packet {
        Packet::Ready0 { ready } | Packet::Ready { ready } => w.u8(0x0c, *ready),
        Packet::State(s) => {
            w.f32s(0x0c, &s.pos);
            w.f32s(0x18, &s.bvel);
            w.f32(0x24, s.theta);
            w.f32(0x28, s.phi);
            w.f32(0x2c, s.psi);
            w.f32(0x30, s.steer);
            w.u8(0x34, s.throttle);
            w.u8(0x35, s.brake);
            w.u8(0x36, s.gear);
            w.u8(0x37, s.auto_shift);
            w.u8(0x38, s.vehicle);
            w.f32(0x39, s.score);
            if profile.has_tick() {
                w.u32(0x3d, s.tick.unwrap_or(0));
            }
            if profile == Profile::Cp4 {
                let p = s.poses.clone().unwrap_or_default();
                w.u8(0x41, p.count);
                w.put(0x42, &p.ages);
                w.f32s(0x44, &p.pos[0]);
                w.f32s(0x50, &p.pos[1]);
                w.f32s(0x5c, &p.theta);
                w.f32s(0x64, &p.phi);
                w.f32s(0x6c, &p.psi);
            }
        }
        Packet::Info(i) => {
            w.text(0x20, 20, &i.truck);
            w.i16(0x34, i.unknown1);
            w.i16(0x36, i.unknown2);
            w.u8(0x38, i.status);
            w.u16(0x3a, i.version);
            w.u32(0x3c, i.location);
            w.u32(0x40, i.skill);
            for (k, v) in i.setup.iter().enumerate() {
                w.u32(0x44 + 4 * k, *v);
            }
            w.u32(0x58, i.team);
        }
        Packet::Ridicule { n: v }
        | Packet::Exit { code: v }
        | Packet::Skill { skill: v }
        | Packet::Location { location: v }
        | Packet::Barrier { code: v }
        | Packet::Go { zero: v }
        | Packet::JoinTeam { team: v }
        | Packet::RaceLoaded { race_id: v }
        | Packet::RaceRelease { race_id: v }
        | Packet::RemovePlayer { dpid: v }
        | Packet::Ping { time: v }
        | Packet::Pong { time: v }
        | Packet::Host { dpid: v } => w.u32(0x0c, *v),
        Packet::Split { truck, next, split } => {
            w.u32(0x0c, *truck);
            w.u32(0x10, *next);
            w.f32(0x14, *split);
        }
        Packet::Quick { text } => w.text(0x0c, 44, text),
        Packet::Truck { truck } => w.text(0x0c, 20, truck),
        Packet::Track { sit, name } => {
            w.text(0x0c, 20, sit);
            w.text(0x20, 80, name);
        }
        Packet::Start { sit, laps, weather, race_id } => {
            w.text(0x0c, 20, sit);
            w.i16(0x20, *laps);
            w.i16(0x22, *weather);
            if profile == Profile::Cp4 {
                w.u32(0x24, race_id.unwrap_or(0));
            }
        }
        Packet::Laps { laps } => w.i16(0x0c, *laps),
        Packet::Positions { positions } => {
            for (n, p) in positions.iter().enumerate() {
                w.f32s(0x0c + 12 * n, p);
            }
        }
        Packet::RaceResult { code, laps_led, laps, total, best } => {
            w.u32(0x0c, *code);
            w.u32(0x10, *laps_led);
            w.u32(0x14, *laps);
            w.f32(0x18, *total);
            w.f32(0x1c, *best);
        }
        Packet::NoTrack { name } => w.text(0x0c, 80, name),
        Packet::Weather { weather: v } | Packet::Horn { truck: v } | Packet::Yeehaw { truck: v } => w.i32(0x0c, *v),
        Packet::Gone | Packet::Kick => {}
        Packet::Lights { vehicle, lamps: b } | Packet::Damage { vehicle, code: b } => {
            w.u32(0x0c, *vehicle);
            w.u32(0x10, *b);
        }
        Packet::TeamPlay { on } => w.u8(0x0c, *on),
        Packet::NewTeam { name, team } => {
            w.text(0x0c, 32, name);
            w.u32(0x2c, *team);
        }
        Packet::Checksum { sit, name, crc } => {
            w.text(0x0c, 20, sit);
            w.text(0x20, 80, name);
            w.u32(0x70, *crc);
        }
        Packet::Progress { truck, segments, total } => {
            w.u32(0x0c, *truck);
            w.u32(0x10, *segments);
            w.f32(0x14, *total);
        }
        Packet::Collision { target, source, linear, angular } => {
            w.u32(0x0c, *target);
            w.u32(0x10, *source);
            w.f32s(0x14, linear);
            w.f32s(0x20, angular);
        }
        Packet::OriginalPhysics { value } => w.i16(0x0c, *value),
        Packet::ParallelPenalty { truck, total_ms } => {
            w.i32(0x0c, *truck);
            w.u32(0x10, *total_ms);
        }
        Packet::Chat { flag, private, text } => {
            w.u8(0x0c, *flag);
            w.u8(0x0d, *private);
            w.text(0x0e, 82, text);
        }
        Packet::AddPlayer { name, dpid } => {
            w.text(0x0c, 80, name);
            w.u32(0x5c, *dpid);
        }
        Packet::ActivatePlayer { name, dpid, flag } => {
            w.text(0x0c, 80, name);
            w.u32(0x5c, *dpid);
            w.u8(0x60, *flag);
        }
        Packet::Rename { dpid, name } => {
            w.u32(0x0c, *dpid);
            w.text(0x10, 80, name);
        }
        Packet::Slot { dpid, slot } => {
            w.u32(0x0c, *dpid);
            w.u16(0x10, *slot);
        }
        Packet::ListState { a, b, c } => {
            w.u8(0x0c, *a);
            w.u8(0x0d, *b);
            w.u8(0x0e, *c);
        }
    }
    Ok(bytes)
}

/// Why strict decoding refused a packet (`decodePacket`'s `reason`). Its text is the JavaScript's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// The voice radio (0x89) under its 20 bytes.
    RadioShort,
    /// The voice radio, which is passed on undecoded.
    Radio,
    /// A type the profile does not have.
    NotInProfile { ty: u8, profile: Profile },
    /// Not the profile's size for the type (shorter, for a packet whose longer form is taken).
    Size { name: &'static str, len: usize, profile: Profile, size: usize },
    /// A CP4 0x02 claiming more than [`CP4_MAX_POSES`] older poses.
    TooManyPoses,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejection::RadioShort => write!(f, "radio shorter than {RADIO_MIN} bytes"),
            Rejection::Radio => f.write_str("radio is not decoded"),
            Rejection::NotInProfile { ty, profile } => write!(f, "type 0x{ty:x} is not in the {profile} profile"),
            Rejection::Size { name, len, profile, size } => write!(f, "{name} is {len} bytes, the {profile} profile has {size}"),
            Rejection::TooManyPoses => write!(f, "more than {CP4_MAX_POSES} older poses"),
        }
    }
}

/// A packet shorter than its 12-byte header (`decodePacket` throws).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortHeader;

impl fmt::Display for ShortHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MTM2 packet shorter than its header")
    }
}

impl std::error::Error for ShortHeader {}

/// A packet read from its bytes: the header's type and sender, and its fields or why they were refused. A refused
/// packet keeps its type and sender so a relay can pass its bytes on.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub ty: u8,
    pub sender: u32,
    pub packet: Result<Packet, Rejection>,
}

/// A packet from its bytes in a profile (`decodePacket`). Strict: the size must be the profile's exactly (at least
/// it, for 0x2a); unknown types, wrong sizes, the voice radio and CP4 states with too many poses are refused.
pub fn decode_packet(bytes: &[u8], profile: Profile) -> Result<Decoded, ShortHeader> {
    if bytes.len() < HEADER {
        return Err(ShortHeader);
    }
    let r = Reader(bytes);
    let ty = r.u8(0);
    let sender = r.u32(8);
    let packet = decode_body(&r, ty, profile);
    Ok(Decoded { ty, sender, packet })
}

fn decode_body(r: &Reader<'_>, ty: u8, profile: Profile) -> Result<Packet, Rejection> {
    let len = r.0.len();
    if ty == RADIO {
        return Err(if len < RADIO_MIN { Rejection::RadioShort } else { Rejection::Radio });
    }
    let def = profile.def(ty).ok_or(Rejection::NotInProfile { ty, profile })?;
    if if def.at_least { len < def.size } else { len != def.size } {
        return Err(Rejection::Size { name: def.name, len, profile, size: def.size });
    }
    if ty == 0x02 && profile == Profile::Cp4 && r.u8(0x41) as usize > CP4_MAX_POSES {
        return Err(Rejection::TooManyPoses);
    }
    let u32_at = |at| r.u32(at);
    Ok(match ty {
        0x01 => Packet::Ready0 { ready: r.u8(0x0c) },
        0x02 => Packet::State(StatePacket {
            pos: r.f32s(0x0c),
            bvel: r.f32s(0x18),
            theta: r.f32(0x24),
            phi: r.f32(0x28),
            psi: r.f32(0x2c),
            steer: r.f32(0x30),
            throttle: r.u8(0x34),
            brake: r.u8(0x35),
            gear: r.u8(0x36),
            auto_shift: r.u8(0x37),
            vehicle: r.u8(0x38),
            score: r.f32(0x39),
            tick: profile.has_tick().then(|| r.u32(0x3d)),
            poses: (profile == Profile::Cp4).then(|| OlderPoses {
                count: r.u8(0x41),
                ages: r.get(0x42),
                pos: [r.f32s(0x44), r.f32s(0x50)],
                theta: r.f32s(0x5c),
                phi: r.f32s(0x64),
                psi: r.f32s(0x6c),
            }),
        }),
        0x03 => Packet::Info(InfoPacket {
            truck: r.text(0x20, 20),
            unknown1: r.i16(0x34),
            unknown2: r.i16(0x36),
            status: r.u8(0x38),
            version: r.u16(0x3a),
            location: r.u32(0x3c),
            skill: r.u32(0x40),
            setup: std::array::from_fn(|k| r.u32(0x44 + 4 * k)),
            team: r.u32(0x58),
        }),
        0x06 => Packet::Ridicule { n: u32_at(0x0c) },
        0x0b => Packet::Split { truck: r.u32(0x0c), next: r.u32(0x10), split: r.f32(0x14) },
        0x0d => Packet::Quick { text: r.text(0x0c, 44) },
        0x0e => Packet::Exit { code: u32_at(0x0c) },
        0x0f => Packet::Truck { truck: r.text(0x0c, 20) },
        0x10 => Packet::Skill { skill: u32_at(0x0c) },
        0x11 => Packet::Location { location: u32_at(0x0c) },
        0x12 => Packet::Track { sit: r.text(0x0c, 20), name: r.text(0x20, 80) },
        0x13 => Packet::Ready { ready: r.u8(0x0c) },
        0x14 => Packet::Start {
            sit: r.text(0x0c, 20),
            laps: r.i16(0x20),
            weather: r.i16(0x22),
            race_id: (profile == Profile::Cp4).then(|| r.u32(0x24)),
        },
        0x15 => Packet::Barrier { code: u32_at(0x0c) },
        0x16 => Packet::Laps { laps: r.i16(0x0c) },
        0x17 => Packet::Positions { positions: std::array::from_fn(|n| r.f32s(0x0c + 12 * n)) },
        0x18 => Packet::RaceResult { code: r.u32(0x0c), laps_led: r.u32(0x10), laps: r.u32(0x14), total: r.f32(0x18), best: r.f32(0x1c) },
        0x19 => Packet::Go { zero: u32_at(0x0c) },
        0x1a => Packet::NoTrack { name: r.text(0x0c, 80) },
        0x1b => Packet::Weather { weather: r.i32(0x0c) },
        0x1c => Packet::Gone,
        0x1d => Packet::Horn { truck: r.i32(0x0c) },
        0x1e => Packet::Yeehaw { truck: r.i32(0x0c) },
        0x1f => Packet::Lights { vehicle: r.u32(0x0c), lamps: r.u32(0x10) },
        0x20 => Packet::Damage { vehicle: r.u32(0x0c), code: r.u32(0x10) },
        0x21 => Packet::TeamPlay { on: r.u8(0x0c) },
        0x22 => Packet::NewTeam { name: r.text(0x0c, 32), team: r.u32(0x2c) },
        0x23 => Packet::JoinTeam { team: u32_at(0x0c) },
        0x24 => Packet::Kick,
        0x25 => Packet::Checksum { sit: r.text(0x0c, 20), name: r.text(0x20, 80), crc: r.u32(0x70) },
        0x26 => Packet::Progress { truck: r.u32(0x0c), segments: r.u32(0x10), total: r.f32(0x14) },
        0x27 => Packet::Collision { target: r.u32(0x0c), source: r.u32(0x10), linear: r.f32s(0x14), angular: r.f32s(0x20) },
        0x28 => Packet::RaceLoaded { race_id: u32_at(0x0c) },
        0x29 => Packet::RaceRelease { race_id: u32_at(0x0c) },
        0x2a => Packet::OriginalPhysics { value: r.i16(0x0c) },
        0x2b => Packet::ParallelPenalty { truck: r.i32(0x0c), total_ms: r.u32(0x10) },
        0x80 => Packet::Chat { flag: r.u8(0x0c), private: r.u8(0x0d), text: r.text(0x0e, 82) },
        0x81 => Packet::AddPlayer { name: r.text(0x0c, 80), dpid: r.u32(0x5c) },
        0x82 => Packet::ActivatePlayer { name: r.text(0x0c, 80), dpid: r.u32(0x5c), flag: r.u8(0x60) },
        0x83 => Packet::RemovePlayer { dpid: u32_at(0x0c) },
        0x84 => Packet::Ping { time: u32_at(0x0c) },
        0x85 => Packet::Pong { time: u32_at(0x0c) },
        0x86 => Packet::Rename { dpid: r.u32(0x0c), name: r.text(0x10, 80) },
        0x87 => Packet::Slot { dpid: r.u32(0x0c), slot: r.u16(0x10) },
        0x88 => Packet::Host { dpid: u32_at(0x0c) },
        0x8a => Packet::ListState { a: r.u8(0x0c), b: r.u8(0x0d), c: r.u8(0x0e) },
        _ => unreachable!("every profile type has a decoder"),
    })
}

// ---- The truck state (0x02) in game units ----

const TURN: f64 = 2.0 * std::f64::consts::PI;
const PI: f64 = std::f64::consts::PI;

/// An angle as the game sends it (`angleToByte`): a whole byte value, 256 per turn, carried in a float.
pub fn angle_to_byte(a: f64) -> f64 {
    let b = (a * (256.0 / TURN)).trunc() % 256.0;
    if b < 0.0 {
        b + 256.0
    } else {
        b
    }
}

/// The angle back from that byte value, within +-pi (`byteToAngle`).
pub fn byte_to_angle(b: f64) -> f64 {
    let a = ((b % 256.0) + 256.0) % 256.0 * (TURN / 256.0);
    if a > PI {
        a - TURN
    } else {
        a
    }
}

/// A pedal 0 to 1 as its byte (`unit`).
fn unit(v: f64) -> u8 {
    (v * 255.0).trunc().clamp(0.0, 255.0) as u8
}

/// Within +-pi, as CP3's and CP4's receivers wrap theta and phi (`wrapPi`); 0 for a non-finite angle.
fn wrap_pi(a: f64) -> f64 {
    let t = ((a + PI) % TURN + TURN) % TURN - PI;
    if t.is_finite() {
        t
    } else {
        0.0
    }
}

/// A truck's state in game units, what 0x02 carries (`stateFields`' input, `stateFromPacket`'s output): feet, ft/s,
/// radians (theta, phi, psi), pedals 0 to 1, gear 1 P to 6 third. The serde form is the JavaScript's object.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruckState {
    pub vehicle: u8,
    pub pos: [f64; 3],
    pub bvel: [f64; 3],
    pub euler: [f64; 3],
    #[serde(default)]
    pub steer: f64,
    #[serde(default)]
    pub throttle: f64,
    #[serde(default)]
    pub brake_rear: f64,
    #[serde(default)]
    pub gear: u8,
    #[serde(default)]
    pub auto_shift: bool,
    #[serde(default)]
    pub score: f64,
    /// The sender's 25 Hz tick (CP3, CP4); `None` from a retail packet, sent as 0 when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u32>,
    /// Up to two older poses, newest first (CP4); `None` from a retail or CP3 packet. Extra poses are not sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poses: Option<Vec<OlderPose>>,
}

/// One older pose CP4's 0x02 carries: `age` ticks before the packet's `tick`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct OlderPose {
    pub age: u8,
    pub pos: [f64; 3],
    pub euler: [f64; 3],
}

const fn f32x3(v: [f64; 3]) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}
const fn f64x3(v: [f32; 3]) -> [f64; 3] {
    [v[0] as f64, v[1] as f64, v[2] as f64]
}

/// The 0x02 fields from a truck's state in game units (`stateFields`). Retail codes the angles and steering as byte
/// values; CP3 and CP4 send them as radians with the tick; CP4 also takes the first two `poses`.
pub fn state_fields(s: &TruckState, profile: Profile) -> StatePacket {
    let mut p = StatePacket {
        pos: f32x3(s.pos),
        bvel: f32x3(s.bvel),
        throttle: unit(s.throttle),
        brake: unit(s.brake_rear),
        gear: s.gear,
        auto_shift: s.auto_shift as u8,
        vehicle: s.vehicle,
        score: s.score as f32,
        ..StatePacket::default()
    };
    if profile == Profile::Retail {
        p.theta = angle_to_byte(s.euler[0]) as f32;
        p.phi = angle_to_byte(s.euler[1]) as f32;
        p.psi = angle_to_byte(s.euler[2]) as f32;
        p.steer = angle_to_byte(s.steer) as f32;
        return p;
    }
    p.theta = s.euler[0] as f32;
    p.phi = s.euler[1] as f32;
    p.psi = s.euler[2] as f32;
    p.steer = s.steer as f32;
    p.tick = Some(s.tick.unwrap_or(0));
    if profile == Profile::Cp4 {
        let poses = s.poses.as_deref().unwrap_or(&[]);
        let poses = &poses[..poses.len().min(CP4_MAX_POSES)];
        let mut o = OlderPoses { count: poses.len() as u8, ..OlderPoses::default() };
        for (i, q) in poses.iter().enumerate() {
            o.ages[i] = q.age;
            o.pos[i] = f32x3(q.pos);
            o.theta[i] = q.euler[0] as f32;
            o.phi[i] = q.euler[1] as f32;
            o.psi[i] = q.euler[2] as f32;
        }
        p.poses = Some(o);
    }
    p
}

/// A decoded 0x02 back in game units (`stateFromPacket`, the inverse of [`state_fields`] to the game's precision), in
/// the profile it was decoded with. The pose is the newest one, the packet's own. CP4's receiver wraps theta and phi
/// and takes psi as it is.
pub fn state_from_packet(p: &StatePacket, profile: Profile) -> TruckState {
    let mut s = TruckState {
        vehicle: p.vehicle,
        pos: f64x3(p.pos),
        bvel: f64x3(p.bvel),
        throttle: p.throttle as f64 / 255.0,
        brake_rear: p.brake as f64 / 255.0,
        gear: p.gear,
        auto_shift: p.auto_shift != 0,
        score: p.score as f64,
        ..TruckState::default()
    };
    if profile == Profile::Retail {
        s.euler = [byte_to_angle(p.theta as f64), byte_to_angle(p.phi as f64), byte_to_angle(p.psi as f64)];
        s.steer = byte_to_angle(p.steer as f64);
        return s;
    }
    s.euler = [wrap_pi(p.theta as f64), wrap_pi(p.phi as f64), p.psi as f64];
    s.steer = p.steer as f64;
    s.tick = p.tick;
    s.poses = p.poses.as_ref().map(|o| {
        (0..(o.count as usize).min(CP4_MAX_POSES))
            .map(|i| OlderPose {
                age: o.ages[i],
                pos: f64x3(o.pos[i]),
                euler: [wrap_pi(o.theta[i] as f64), wrap_pi(o.phi[i] as f64), o.psi[i] as f64],
            })
            .collect()
    });
    s
}

// ---- Ping times (0x84, 0x85) ----

/// The game's ping clock (`pingTime`): milliseconds times 1179.648, as a u32 (wrapping, as the clock does).
pub fn ping_time(ms: f64) -> u32 {
    let t = (ms * 1179.648).trunc();
    if t.is_finite() {
        t.rem_euclid(4_294_967_296.0) as u32
    } else {
        0
    }
}

/// The round trip in milliseconds from a ping's echoed time and now (`pingMs`, 0x120000 ticks a second).
pub fn ping_ms(sent: u32, now_ticks: u32) -> f64 {
    now_ticks.wrapping_sub(sent) as f64 * 1000.0 / 0x120000 as f64
}
