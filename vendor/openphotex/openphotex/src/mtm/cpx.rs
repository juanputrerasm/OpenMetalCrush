//! Ports `src/mtm/cpx.ts`: `WORLD\<stem>.CPX`, the MTM2 race-rules sidecar ("MCPX" v1.0), byte reader and writer.
//!
//! The checkpoint map of a new-style drag, a Parallel race or a race with split checkpoints, and for drag and
//! Parallel the walls and the lead-in courses. Traxx 1.8.2 writes it (TrackPOD/TrackPODRaceRules.cpp CpxBuildEx)
//! and reads it back (CpxParse); this module is the byte codec only. What a file must say to be applied (the
//! modes, the laps, the slot and role rules, the wall bends, the lead-in rules) is the tool's.
//!
//! Layout, little-endian, every unwritten byte 0 (Traxx builds into a calloc'd buffer):
//!
//! ```text
//! 0    "MCPX"
//! 4    u16 major = 1 (a reader refuses a newer major; the minor is ignored)
//! 6    u16 minor = 0
//! 8    u32 header size = 32 (the directory starts here)
//! 12   u32 chunk count
//! 16   16 bytes flags and reserved, 0
//! 32   directory, 16 bytes an entry: id[4], u32 version = 1, u32 offset, u32 size.
//!      Traxx writes RULE, CPBX, then WALL and WPNT when there are walls, then COUR when there
//!      are lead-ins, the chunks contiguous in that order right after the directory. A reader
//!      skips unknown ids, and the first entry of an id is that chunk even when it is unusable.
//!
//! RULE (32 bytes)
//!       0  u16 mode (1 new-style drag, 2 Parallel, 3 a race with split checkpoints)
//!       2  u16 laps (drag: 0 looped, 1 one run; otherwise 0)
//!       4  u32 time-out ms (0 = the engine's default)
//!       8  u32 wall penalty ms (Traxx: 5000, 0 in mode 3)
//!       12 u32 re-arm ms (Traxx: 1000, 0 in mode 3)
//!       16 16 bytes flags and reserved, 0
//!
//! The other chunks start with a record header: u32 count, u16 record size, u16 0. A reader
//! takes the record size from the file, so a later, longer record still reads.
//!
//! CPBX  up to 800 records (100 slots of 8 copies) of 24 bytes, one per checkpoint box in the
//!       .SIT's order:
//!       0  u16 slot (0-based)    2 u8 role (1 pre-stage, 2 stage, 3 launch, 4 finish, 5 gate)
//!       3  u8 split (0 none, 1 any copy, 2 per lane)    4 u8 lane (1 or 2 for per lane, else 0)
//!       5  u8 ground line (1 = the engine paints the checkpoint's line)
//!       6  u16 psi, 1/65536 turn    8 i32 x, 12 i32 y (height), 16 i32 z, 1/256 ft
//!       20 u32 0
//!       The position and heading are a fingerprint of the box as the .SIT states it.
//!
//! WALL  up to 64 records of 48 bytes:
//!       0  char[32] name, NUL-padded (Traxx copies 31 bytes, so byte 31 is always 0)
//!       32 u32 first point (a running index into WPNT)    36 u16 point count
//!       38 u8 side (0 none, 1 inside, 2 outside)    39 u8 flags (1 closed, 2 no ground line)
//!       40 i32 thickness, 44 i32 height, 1/256 ft
//! WPNT  up to 8192 records of 24 bytes, the walls' points wall after wall (about one per 8 ft):
//!       0 i32 x, 4 i32 z, 8 i32 base y (the ground plus `above`), 12 i32 bend, 16 i32 above,
//!       all 1/256 ft; 20 u8 gap (bit 0: the stretch after this point is open), 21..23 0
//!       A WPNT with no WALL entry carries no walls.
//! COUR  up to 5 records of 8 bytes:
//!       0 u8 course, 1 u8 flags (bit 0 first pass only), 2 u8 then course, 3..7 0
//! ```
//!
//! Numbers are `f64`, as the TypeScript's, so the writer refuses a fraction or an out-of-range value with the
//! same message.

use super::ghost::js::num;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const CPX_MAGIC: &str = "MCPX";
pub const CPX_HEADER: usize = 32;
pub const CPX_DIRENTRY: usize = 16;
pub const CPX_RULE_SIZE: usize = 32;
/// The record header every chunk but RULE starts with: count, record size, 0.
pub const CPX_CHUNKHEAD: usize = 8;
pub const CPX_BOX_STRIDE: usize = 24;
pub const CPX_WALL_STRIDE: usize = 48;
pub const CPX_POINT_STRIDE: usize = 24;
pub const CPX_COURSE_STRIDE: usize = 8;
/// 100 slots of 8 copies.
pub const CPX_MAX_BOXES: usize = 800;
pub const CPX_MAX_WALLS: usize = 64;
pub const CPX_MAX_POINTS: usize = 8192;
pub const CPX_MAX_COURSES: usize = 5;
pub const CPX_WALL_NAME_LEN: usize = 32;
/// Positions, wall lengths and heights are in 1/256 ft.
pub const CPX_UNITS_PER_FT: u32 = 256;
/// psi is in 1/65536 of a turn.
pub const CPX_PSI_UNITS: u32 = 65536;

pub const CPX_MODE_DRAG: u16 = 1;
pub const CPX_MODE_PARALLEL: u16 = 2;
pub const CPX_MODE_RACE: u16 = 3;
pub const CPX_ROLE_PRESTAGE: u8 = 1;
pub const CPX_ROLE_STAGE: u8 = 2;
pub const CPX_ROLE_LAUNCH: u8 = 3;
pub const CPX_ROLE_FINISH: u8 = 4;
pub const CPX_ROLE_GATE: u8 = 5;
pub const CPX_SPLIT_NONE: u8 = 0;
pub const CPX_SPLIT_ANY: u8 = 1;
pub const CPX_SPLIT_LANE: u8 = 2;
pub const CPX_WALL_CLOSED: u8 = 1;
pub const CPX_WALL_NOLINE: u8 = 2;
pub const CPX_COURSE_FIRST_PASS: u8 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxRule {
    pub mode: f64,
    pub laps: f64,
    pub timeout_ms: f64,
    pub penalty_ms: f64,
    pub rearm_ms: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxBox {
    pub slot: f64,
    pub role: f64,
    pub split: f64,
    pub lane: f64,
    /// The byte as stored; bit 0 is the ground line.
    pub ground_line: f64,
    /// 1/65536 turn.
    pub psi: f64,
    /// 1/256 ft: x, y (height) and z.
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A wall as `write_cpx` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWriteWall {
    /// At most 31 characters.
    pub name: String,
    /// The wall's first point in the point list, and how many it has.
    pub first: f64,
    pub count: f64,
    pub side: f64,
    /// `CPX_WALL_CLOSED | CPX_WALL_NOLINE`, as stored.
    pub flags: f64,
    /// 1/256 ft.
    pub thickness: f64,
    pub height: f64,
}

/// A wall as `read_cpx` gives it: the stored fields and the flags' bits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWall {
    pub name: String,
    pub first: f64,
    pub count: f64,
    pub side: f64,
    pub flags: f64,
    pub thickness: f64,
    pub height: f64,
    pub closed: bool,
    pub noline: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWallPoint {
    /// 1/256 ft.
    pub x: f64,
    pub z: f64,
    pub base_y: f64,
    pub bend: f64,
    pub above: f64,
    /// The byte as stored; bit 0 is the gap.
    pub gap: f64,
}

/// A lead-in course as `write_cpx` takes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWriteCourse {
    pub course: f64,
    /// `CPX_COURSE_FIRST_PASS`, as stored.
    pub flags: f64,
    pub then_course: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxCourse {
    pub course: f64,
    pub flags: f64,
    pub then_course: f64,
    pub first_pass_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxChunkEntry {
    pub id: String,
    pub version: u32,
    pub offset: u32,
    pub size: u32,
}

/// Why part of a .CPX could not be read. `code` is one of the TS `CpxErrorCode` identifiers: the file-level codes
/// (NOT_CPX, NEWER_MAJOR, DIRECTORY_CUT) leave nothing decoded; a chunk's code leaves that chunk's field `None`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxDefect {
    pub code: String,
    /// The chunk id, or `None` for the header and directory.
    pub chunk: Option<String>,
    /// The number the code is about (a version or a count).
    pub value: Option<f64>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cpx {
    pub major: u16,
    pub minor: u16,
    pub header_size: u32,
    /// Every directory entry, in file order (unknown ids and duplicates included).
    pub directory: Vec<CpxChunkEntry>,
    pub rule: Option<CpxRule>,
    pub boxes: Option<Vec<CpxBox>>,
    pub box_stride: u32,
    /// `None` when the file has no usable WALL chunk; empty for a WALL chunk of 0 walls.
    pub walls: Option<Vec<CpxWall>>,
    pub wall_stride: u32,
    pub points: Option<Vec<CpxWallPoint>>,
    pub point_stride: u32,
    pub courses: Option<Vec<CpxCourse>>,
    pub course_stride: u32,
    pub errors: Vec<CpxDefect>,
}

/// What `write_cpx` writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CpxWriteInput {
    pub rule: CpxRule,
    pub boxes: Vec<CpxBox>,
    /// WALL and WPNT are written only when there is at least one wall.
    #[serde(default)]
    pub walls: Option<Vec<CpxWriteWall>>,
    #[serde(default)]
    pub points: Option<Vec<CpxWallPoint>>,
    /// COUR is written only when there is at least one course.
    #[serde(default)]
    pub courses: Option<Vec<CpxWriteCourse>>,
}

/// The defect sink `usable` and `list` report to.
type Fail<'a> = dyn FnMut(&str, Option<&str>, String, Option<f64>) + 'a;

fn r16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn r32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn i32at(b: &[u8], o: usize) -> f64 {
    r32(b, o) as i32 as f64
}

/// Four bytes as their Latin-1 code points (`String.fromCharCode`).
fn id_at(b: &[u8], o: usize) -> String {
    b[o..o + 4].iter().map(|&c| c as char).collect()
}

/// `isCpx`.
pub fn is_cpx(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == CPX_MAGIC.as_bytes()
}

/// Read a .CPX. Never fails: what cannot be read is listed in `errors` (stable codes) and its part is `None`.
/// Unknown chunks are skipped, the first entry of an id wins, record sizes come from the file, and a defect in one
/// chunk does not stop the others being read. Whether the map is valid for its mode is not checked here.
/// `readCpx`.
pub fn read_cpx(bytes: &[u8]) -> Cpx {
    let mut out = Cpx {
        major: 0,
        minor: 0,
        header_size: 0,
        directory: Vec::new(),
        rule: None,
        boxes: None,
        box_stride: 0,
        walls: None,
        wall_stride: 0,
        points: None,
        point_stride: 0,
        courses: None,
        course_stride: 0,
        errors: Vec::new(),
    };
    let len = bytes.len();
    let mut errors: Vec<CpxDefect> = Vec::new();
    let mut fail = |code: &str, chunk: Option<&str>, message: String, value: Option<f64>| {
        errors.push(CpxDefect { code: code.to_string(), chunk: chunk.map(str::to_string), value, message });
    };
    if len < CPX_HEADER || !is_cpx(bytes) {
        fail("NOT_CPX", None, "CPX: not an MCPX file".into(), None);
        out.errors = errors;
        return out;
    }
    out.major = r16(bytes, 4);
    out.minor = r16(bytes, 6);
    if out.major > 1 {
        let m = out.major;
        fail("NEWER_MAJOR", None, format!("CPX: major version {m} needs a newer reader"), Some(m as f64));
        out.errors = errors;
        return out;
    }
    let header_size = r32(bytes, 8) as usize;
    let count = r32(bytes, 12) as usize;
    out.header_size = header_size as u32;
    if header_size < CPX_HEADER || header_size > len || count > (len - header_size) / CPX_DIRENTRY {
        fail("DIRECTORY_CUT", None, "CPX: the chunk directory does not fit the file".into(), None);
        out.errors = errors;
        return out;
    }
    let mut first: HashMap<String, CpxChunkEntry> = HashMap::new();
    for i in 0..count {
        let e = header_size + i * CPX_DIRENTRY;
        let entry =
            CpxChunkEntry { id: id_at(bytes, e), version: r32(bytes, e + 4), offset: r32(bytes, e + 8), size: r32(bytes, e + 12) };
        first.entry(entry.id.clone()).or_insert_with(|| entry.clone());
        out.directory.push(entry);
    }

    // A chunk's place in the file: usable when it is version 1 and lies inside the file, at least `min` bytes long.
    let usable = |fail: &mut Fail, id: &str, min: usize| {
        let e = first.get(id)?;
        if e.version != 1 {
            fail(
                &format!("{id}_VERSION"),
                Some(id),
                format!("CPX: {id} chunk version {} is not readable", e.version),
                Some(e.version as f64),
            );
            return None;
        }
        let (offset, size) = (e.offset as usize, e.size as usize);
        if offset > len || size > len - offset || size < min {
            fail(&format!("{id}_CUT"), Some(id), format!("CPX: the {id} chunk runs past the end of the file or is too small"), None);
            return None;
        }
        Some(e.clone())
    };
    // A record list: its count, stride and start, or `None` with the defect.
    let list = |fail: &mut Fail,
                e: &CpxChunkEntry,
                cap: usize,
                stride: usize,
                over: &str,
                cut: &str,
                what: &str| {
        let o = e.offset as usize;
        let n = r32(bytes, o) as usize;
        let s = r16(bytes, o + 4) as usize;
        if n > cap {
            fail(over, Some(&e.id), format!("CPX: {n} {what}, more than the {cap} the format allows"), Some(n as f64));
            return None;
        }
        if s < stride || n > (e.size as usize - CPX_CHUNKHEAD) / s {
            fail(cut, Some(&e.id), format!("CPX: the {} records do not fit their chunk", e.id), None);
            return None;
        }
        Some((n, s, o + CPX_CHUNKHEAD))
    };

    if !first.contains_key("RULE") {
        fail("NO_RULE", None, "CPX: no RULE chunk".into(), None);
    }
    if !first.contains_key("CPBX") {
        fail("NO_CPBX", None, "CPX: no CPBX chunk".into(), None);
    }

    if let Some(rule) = usable(&mut fail, "RULE", CPX_RULE_SIZE) {
        let o = rule.offset as usize;
        out.rule = Some(CpxRule {
            mode: r16(bytes, o) as f64,
            laps: r16(bytes, o + 2) as f64,
            timeout_ms: r32(bytes, o + 4) as f64,
            penalty_ms: r32(bytes, o + 8) as f64,
            rearm_ms: r32(bytes, o + 12) as f64,
        });
    }

    let cpbx = usable(&mut fail, "CPBX", CPX_CHUNKHEAD);
    let boxes = cpbx.and_then(|e| {
        list(&mut fail, &e, CPX_MAX_BOXES, CPX_BOX_STRIDE, "BOXES_OVER_CAP", "BOX_LIST_CUT", "checkpoint boxes")
    });
    if let Some((n, s, at)) = boxes {
        out.box_stride = s as u32;
        out.boxes = Some(
            (0..n)
                .map(|i| {
                    let r = at + i * s;
                    CpxBox {
                        slot: r16(bytes, r) as f64,
                        role: bytes[r + 2] as f64,
                        split: bytes[r + 3] as f64,
                        lane: bytes[r + 4] as f64,
                        ground_line: bytes[r + 5] as f64,
                        psi: r16(bytes, r + 6) as f64,
                        x: i32at(bytes, r + 8),
                        y: i32at(bytes, r + 12),
                        z: i32at(bytes, r + 16),
                    }
                })
                .collect(),
        );
    }

    if first.contains_key("WALL") && !first.contains_key("WPNT") {
        fail("WALL_WITHOUT_WPNT", Some("WALL"), "CPX: a WALL chunk without a WPNT chunk".into(), None);
    }
    let wall = usable(&mut fail, "WALL", CPX_CHUNKHEAD);
    let wpnt = usable(&mut fail, "WPNT", CPX_CHUNKHEAD);
    let walls = wall.and_then(|e| list(&mut fail, &e, CPX_MAX_WALLS, CPX_WALL_STRIDE, "WALLS_OVER_CAP", "WALL_LIST_CUT", "walls"));
    if let Some((n, s, at)) = walls {
        out.wall_stride = s as u32;
        out.walls = Some(
            (0..n)
                .map(|i| {
                    let r = at + i * s;
                    // 31 bytes: the 32nd is always the terminator.
                    let name: String =
                        bytes[r..r + CPX_WALL_NAME_LEN - 1].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
                    let flags = bytes[r + 39];
                    CpxWall {
                        name,
                        first: r32(bytes, r + 32) as f64,
                        count: r16(bytes, r + 36) as f64,
                        side: bytes[r + 38] as f64,
                        flags: flags as f64,
                        thickness: i32at(bytes, r + 40),
                        height: i32at(bytes, r + 44),
                        closed: flags & CPX_WALL_CLOSED != 0,
                        noline: flags & CPX_WALL_NOLINE != 0,
                    }
                })
                .collect(),
        );
    }
    let points = wpnt.and_then(|e| {
        list(&mut fail, &e, CPX_MAX_POINTS, CPX_POINT_STRIDE, "POINTS_OVER_CAP", "POINT_LIST_CUT", "wall points")
    });
    if let Some((n, s, at)) = points {
        out.point_stride = s as u32;
        out.points = Some(
            (0..n)
                .map(|i| {
                    let r = at + i * s;
                    CpxWallPoint {
                        x: i32at(bytes, r),
                        z: i32at(bytes, r + 4),
                        base_y: i32at(bytes, r + 8),
                        bend: i32at(bytes, r + 12),
                        above: i32at(bytes, r + 16),
                        gap: bytes[r + 20] as f64,
                    }
                })
                .collect(),
        );
    }

    let cour = usable(&mut fail, "COUR", CPX_CHUNKHEAD);
    let courses = cour.and_then(|e| {
        list(&mut fail, &e, CPX_MAX_COURSES, CPX_COURSE_STRIDE, "COURSES_OVER_CAP", "COURSE_LIST_CUT", "lead-in courses")
    });
    if let Some((n, s, at)) = courses {
        out.course_stride = s as u32;
        out.courses = Some(
            (0..n)
                .map(|i| {
                    let r = at + i * s;
                    let flags = bytes[r + 1];
                    CpxCourse {
                        course: bytes[r] as f64,
                        flags: flags as f64,
                        then_course: bytes[r + 2] as f64,
                        first_pass_only: flags & CPX_COURSE_FIRST_PASS != 0,
                    }
                })
                .collect(),
        );
    }
    out.errors = errors;
    out
}

fn is_integer(x: f64) -> bool {
    x.is_finite() && x.trunc() == x
}

struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, o: usize, x: f64, what: &str) -> Result<(), String> {
        if !is_integer(x) || !(0.0..=255.0).contains(&x) {
            return Err(format!("CPX: {what} {} is not 0..255", num(x)));
        }
        self.0[o] = x as u8;
        Ok(())
    }
    fn u16(&mut self, o: usize, x: f64, what: &str) -> Result<(), String> {
        if !is_integer(x) || !(0.0..=65535.0).contains(&x) {
            return Err(format!("CPX: {what} {} is not 0..65535", num(x)));
        }
        self.set16(o, x as u16);
        Ok(())
    }
    /// A 32-bit field: a signed or an unsigned value, stored as its 32 bits.
    fn w32(&mut self, o: usize, x: f64, what: &str) -> Result<(), String> {
        if !is_integer(x) || x < -2147483648.0 || x > 4294967295.0 {
            return Err(format!("CPX: {what} {} does not fit 32 bits", num(x)));
        }
        self.set32(o, crate::js::to_uint32(x));
        Ok(())
    }
    fn set16(&mut self, o: usize, x: u16) {
        self.0[o..o + 2].copy_from_slice(&x.to_le_bytes());
    }
    fn set32(&mut self, o: usize, x: u32) {
        self.0[o..o + 4].copy_from_slice(&x.to_le_bytes());
    }
    fn id(&mut self, o: usize, s: &str) {
        self.0[o..o + 4].copy_from_slice(&s.as_bytes()[..4]);
    }
    fn dir(&mut self, k: usize, s: &str, off: usize, size: usize) {
        let e = CPX_HEADER + k * CPX_DIRENTRY;
        self.id(e, s);
        self.set32(e + 4, 1);
        self.set32(e + 8, off as u32);
        self.set32(e + 12, size as u32);
    }
}

/// Write a .CPX exactly as Traxx 1.8.2 lays one out: RULE, CPBX, then WALL and WPNT when `walls` is not empty,
/// then COUR when `courses` is not empty, contiguous after the directory, every other byte 0. The records are
/// written as given (the caller sorts, ranks and validates them); this fails (with the TS `RangeError` message)
/// only for what the file cannot hold. `writeCpx`.
pub fn write_cpx(input: &CpxWriteInput) -> Result<Vec<u8>, String> {
    let walls: &[CpxWriteWall] = input.walls.as_deref().unwrap_or(&[]);
    let points: &[CpxWallPoint] = if walls.is_empty() { &[] } else { input.points.as_deref().unwrap_or(&[]) };
    let courses: &[CpxWriteCourse] = input.courses.as_deref().unwrap_or(&[]);
    let boxes = &input.boxes;
    if boxes.len() > CPX_MAX_BOXES {
        return Err(format!("CPX: {} checkpoint boxes (at most {CPX_MAX_BOXES})", boxes.len()));
    }
    if walls.len() > CPX_MAX_WALLS {
        return Err(format!("CPX: {} walls (at most {CPX_MAX_WALLS})", walls.len()));
    }
    if points.len() > CPX_MAX_POINTS {
        return Err(format!("CPX: {} wall points (at most {CPX_MAX_POINTS})", points.len()));
    }
    if courses.len() > CPX_MAX_COURSES {
        return Err(format!("CPX: {} lead-in courses (at most {CPX_MAX_COURSES})", courses.len()));
    }

    let nchunks = (if walls.is_empty() { 2 } else { 4 }) + usize::from(!courses.is_empty());
    let rule_off = CPX_HEADER + nchunks * CPX_DIRENTRY;
    let cpbx_off = rule_off + CPX_RULE_SIZE;
    let cpbx_size = CPX_CHUNKHEAD + boxes.len() * CPX_BOX_STRIDE;
    let mut total = cpbx_off + cpbx_size;
    let wall_off = total;
    let wall_size = CPX_CHUNKHEAD + walls.len() * CPX_WALL_STRIDE;
    let wpnt_off = wall_off + wall_size;
    let wpnt_size = CPX_CHUNKHEAD + points.len() * CPX_POINT_STRIDE;
    if !walls.is_empty() {
        total = wpnt_off + wpnt_size;
    }
    let cour_off = total;
    let cour_size = CPX_CHUNKHEAD + courses.len() * CPX_COURSE_STRIDE;
    if !courses.is_empty() {
        total = cour_off + cour_size;
    }

    let mut out = Out(vec![0; total]);
    out.id(0, CPX_MAGIC);
    out.set16(4, 1);
    out.set16(6, 0);
    out.set32(8, CPX_HEADER as u32);
    out.set32(12, nchunks as u32);
    out.dir(0, "RULE", rule_off, CPX_RULE_SIZE);
    out.dir(1, "CPBX", cpbx_off, cpbx_size);
    if !walls.is_empty() {
        out.dir(2, "WALL", wall_off, wall_size);
        out.dir(3, "WPNT", wpnt_off, wpnt_size);
    }
    if !courses.is_empty() {
        out.dir(nchunks - 1, "COUR", cour_off, cour_size);
    }

    let r = &input.rule;
    out.u16(rule_off, r.mode, "mode")?;
    out.u16(rule_off + 2, r.laps, "laps")?;
    out.w32(rule_off + 4, r.timeout_ms, "time-out")?;
    out.w32(rule_off + 8, r.penalty_ms, "wall penalty")?;
    out.w32(rule_off + 12, r.rearm_ms, "re-arm time")?;

    out.set32(cpbx_off, boxes.len() as u32);
    out.set16(cpbx_off + 4, CPX_BOX_STRIDE as u16);
    for (i, b) in boxes.iter().enumerate() {
        let o = cpbx_off + CPX_CHUNKHEAD + i * CPX_BOX_STRIDE;
        let what = format!("checkpoint box {}", i + 1);
        out.u16(o, b.slot, &format!("{what} slot"))?;
        out.u8(o + 2, b.role, &format!("{what} role"))?;
        out.u8(o + 3, b.split, &format!("{what} split"))?;
        out.u8(o + 4, b.lane, &format!("{what} lane"))?;
        out.u8(o + 5, b.ground_line, &format!("{what} ground line"))?;
        out.u16(o + 6, b.psi, &format!("{what} psi"))?;
        out.w32(o + 8, b.x, &format!("{what} x"))?;
        out.w32(o + 12, b.y, &format!("{what} y"))?;
        out.w32(o + 16, b.z, &format!("{what} z"))?;
    }

    if !walls.is_empty() {
        out.set32(wall_off, walls.len() as u32);
        out.set16(wall_off + 4, CPX_WALL_STRIDE as u16);
        for (i, w) in walls.iter().enumerate() {
            let o = wall_off + CPX_CHUNKHEAD + i * CPX_WALL_STRIDE;
            let what = format!("wall {}", i + 1);
            let units: Vec<u16> = w.name.encode_utf16().collect();
            if units.len() > CPX_WALL_NAME_LEN - 1 {
                return Err(format!("CPX: {what} name \"{}\" is longer than 31 characters", w.name));
            }
            for (k, &c) in units.iter().enumerate() {
                if c == 0 || c > 255 {
                    return Err(format!("CPX: {what} name \"{}\" has a character the file cannot hold", w.name));
                }
                out.0[o + k] = c as u8;
            }
            out.w32(o + 32, w.first, &format!("{what} first point"))?;
            if w.first < 0.0 {
                return Err(format!("CPX: {what} first point {} is negative", num(w.first)));
            }
            out.u16(o + 36, w.count, &format!("{what} point count"))?;
            out.u8(o + 38, w.side, &format!("{what} side"))?;
            out.u8(o + 39, w.flags, &format!("{what} flags"))?;
            out.w32(o + 40, w.thickness, &format!("{what} thickness"))?;
            out.w32(o + 44, w.height, &format!("{what} height"))?;
        }
        out.set32(wpnt_off, points.len() as u32);
        out.set16(wpnt_off + 4, CPX_POINT_STRIDE as u16);
        for (i, p) in points.iter().enumerate() {
            let o = wpnt_off + CPX_CHUNKHEAD + i * CPX_POINT_STRIDE;
            let what = format!("wall point {}", i + 1);
            out.w32(o, p.x, &format!("{what} x"))?;
            out.w32(o + 4, p.z, &format!("{what} z"))?;
            out.w32(o + 8, p.base_y, &format!("{what} base y"))?;
            out.w32(o + 12, p.bend, &format!("{what} bend"))?;
            out.w32(o + 16, p.above, &format!("{what} above"))?;
            out.u8(o + 20, p.gap, &format!("{what} gap"))?;
        }
    }

    if !courses.is_empty() {
        out.set32(cour_off, courses.len() as u32);
        out.set16(cour_off + 4, CPX_COURSE_STRIDE as u16);
        for (i, c) in courses.iter().enumerate() {
            let o = cour_off + CPX_CHUNKHEAD + i * CPX_COURSE_STRIDE;
            let what = format!("lead-in {}", i + 1);
            out.u8(o, c.course, &format!("{what} course"))?;
            out.u8(o + 1, c.flags, &format!("{what} flags"))?;
            out.u8(o + 2, c.then_course, &format!("{what} then course"))?;
        }
    }
    Ok(out.0)
}
