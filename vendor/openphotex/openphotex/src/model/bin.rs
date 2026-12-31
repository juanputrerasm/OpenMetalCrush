//! Ports `src/model/bin.ts`: .BIN models, the MRGL command stream of Monster Truck Madness 1 and 2, CART Precision
//! Racing, Terminal Velocity, Fury3 and Hellbender.
//!
//! A model is a sequence of 32-bit little-endian records, each an opcode word followed by its payload. It opens
//! with MRGL_MAGNIFY (the model's scale power) and the model's vertex list, then state records (texture, colour,
//! material) and facets, and ends at MRGL_EOL. An ANIMATED_BIN is not geometry at all but a keyframe control file
//! naming the frame models; an LWO signature marks a LightWave object the engine never draws.
//!
//! This returns the model as the file states it: raw vertex words, faces in file order with the state in force
//! when each was read. Scaling, axes, triangulation and shading are the consumer's; see docs/BIN.md and
//! `BIN_GEOMETRY_DIVISOR`.

const SIGNATURE_LWO: i32 = 0x4d52_4f46;
const SIGNATURE_ANIMATED_BIN: i32 = 0x0000_0020;
const MAX_CORNERS_PER_FACE: i32 = 256;
const MAX_VERTICES: i32 = 200_000;

/// MRGL record opcodes, transcribed from the engine's 3D.H by way of Traxx_OnGoing_Updates
/// TrackPOD/TrackPODModel.cpp:27-78. They are DECIMAL in the engine. `MRGL`.
#[allow(missing_docs)]
pub mod mrgl {
    pub const EOL: i32 = 0;
    pub const ORGIN: i32 = 1;
    pub const VLIST: i32 = 2;
    pub const ILIST: i32 = 3;
    pub const TLIST: i32 = 4;
    pub const FACET: i32 = 5;
    pub const GFACET: i32 = 6;
    pub const TFACET: i32 = 7;
    pub const GTFACET: i32 = 8;
    pub const ICALL: i32 = 9;
    pub const COLOR: i32 = 10;
    pub const SCALL: i32 = 11;
    pub const ORDER: i32 = 12;
    pub const TEXTURE: i32 = 13;
    pub const FACETTMAP: i32 = 14;
    pub const TTFACET: i32 = 15;
    pub const TCALL: i32 = 16;
    pub const FACETTTMAP: i32 = 17;
    pub const JUMP: i32 = 18;
    pub const MAGNIFY: i32 = 20;
    pub const PTFACET: i32 = 21;
    pub const OUTLINE: i32 = 22;
    pub const ZBUFFERPOLY: i32 = 23;
    pub const ZFACETTMAP: i32 = 24;
    pub const ZFACET: i32 = 25;
    pub const ZTFACET: i32 = 26;
    pub const ZGFACET: i32 = 27;
    pub const TEXTURECYCLE: i32 = 29;
    pub const FFACETTMAP: i32 = 30;
    pub const CLIST: i32 = 31;
    pub const KEYFRAME: i32 = 32;
    pub const XTFACET: i32 = 33;
    pub const ZPFACETTMAP: i32 = 34;
    pub const ZGFACETTMAP: i32 = 41;
    pub const UZFACETTTMAP: i32 = 51;
    pub const UZFACETTMAP: i32 = 52;
    pub const ZXFACETTMAP: i32 = 56;
    pub const OPACITY: i32 = 61;
    pub const TEXTURE64: i32 = 62;
    pub const MATERIAL: i32 = 63;
    pub const MATFACET: i32 = 64;
    /// Not in the Traxx fork's table; found by JSPod against real models.
    pub const KEYFRAME64: i32 = 65;
    pub const MATERIAL2: i32 = 66;
    pub const NORMALMAP: i32 = 67;
}
use mrgl as M;

/// Facets with per-corner texture coordinates. MATFACET also takes the current material. `BIN_MAPPED_FACETS`.
pub const BIN_MAPPED_FACETS: [i32; 9] =
    [M::FACETTTMAP, M::ZFACETTMAP, M::ZPFACETTMAP, M::ZGFACETTMAP, M::UZFACETTTMAP, M::UZFACETTMAP, M::FACETTMAP, M::MATFACET, M::ZXFACETTMAP];
/// Facets with vertex indices only. `BIN_UNMAPPED_FACETS`.
pub const BIN_UNMAPPED_FACETS: [i32; 4] = [M::FACET, M::ZFACET, M::GFACET, M::TTFACET];
/// Legacy transparent (colour-keyed) face types, for faces with no material. `BIN_TRANSPARENT_FACE_TYPES`.
pub const BIN_TRANSPARENT_FACE_TYPES: [i32; 3] = [0x11, 0x33, 0x38];
/// The untextured face type that takes its colour from the preceding MRGL_COLOR. `BIN_SOLID_FACE_TYPE`.
pub const BIN_SOLID_FACE_TYPE: i32 = 0x19;

/// MRGL_MATERIAL flag bits: what decides whether a face is glass, a foliage cutout, additive, two-sided or
/// emissive. Values established by JSPod's BIN viewer against real models. `MRGLMAT`.
#[allow(missing_docs)]
pub mod mrglmat {
    pub const LIT: u32 = 0x0001;
    pub const BLEND: u32 = 0x0004;
    pub const ALPHATEST: u32 = 0x0008;
    pub const ADDITIVE: u32 = 0x0010;
    pub const TWOSIDED: u32 = 0x0080;
    pub const NOZWRITE: u32 = 0x0100;
    pub const EMISSIVE: u32 = 0x0200;
    pub const TINT: u32 = 0x0400;
    pub const ALPHAREF: u32 = 0x0800;
    pub const TEXSOLID: u32 = 0x2000;
}
/// MRGL_MATERIAL2 flag bits. `MRGLMAT2`.
pub mod mrglmat2 {
    pub const NORMALMAP: u32 = 0x0001;
}

/// Texture coordinates: a face's u and v are 16.16 texels in a 256-texel square, whatever the texture's own size, so
/// one texture across is 2^24, and the square repeats (a coordinate outside it wraps). `BIN_UV_SCALE`; docs/BIN.md,
/// "Texture coordinates".
pub const BIN_UV_SCALE: f64 = 0x1000000 as f64;

/// Geometry divisors: editor units per vertex = (raw >> 1) * 65536 / (magnify * divisor). `BIN_GEOMETRY_DIVISOR`.
///
/// The TV-family engines size a model as world = raw * 65536 / magnify on the full int32 (FuryEdit.exe 0x4053b0,
/// and every .DEF header's hit radius agrees). Those world units are the placement units, so the divisor follows
/// from each game's world units per 64-unit editor cell: TV/F3 2^20 per cell (divisor 8192), HB 2^19 per cell
/// (divisor 4096). MTM and CPR use 64.
pub mod bin_geometry_divisor {
    pub const LEGACY: f64 = 64.0;
    pub const HELLBENDER: f64 = 4096.0;
    pub const TERMINAL_VELOCITY: f64 = 8192.0;
}

/// The fork caps stored model texture names at MODELTEXNAMELEN, the POD1 name budget. A name that fills all 64
/// bytes of a TEXTURE64 record is not NUL-terminated in the file. `BIN_TEXTURE_NAME_MAX`.
pub const BIN_TEXTURE_NAME_MAX: usize = 31;

/// Record lengths in ints for records the walk steps over, mirroring the engine's MRGLSizeRaw() via the fork's
/// mrglSkipInts (TrackPODModel.cpp:104-192). keyFrameStruct is 344 bytes, keyFrame64Struct 4376; jumpStruct is
/// followed at render time but the engine's load-time validate walk strides it by 8.
fn fixed_ints(token: i32) -> Option<i64> {
    Some(match token {
        M::ORGIN => 4,
        M::ICALL => 8,
        M::SCALL => 2,
        M::ORDER => 7,
        M::TCALL => 5,
        M::MAGNIFY => 2,
        M::ZBUFFERPOLY => 3,
        M::OPACITY => 2,
        M::MATERIAL => 12,
        M::MATERIAL2 => 8,
        M::NORMALMAP => 18,
        M::KEYFRAME => 86,
        M::KEYFRAME64 => 1094,
        M::JUMP => 2,
        _ => return None,
    })
}

fn counted3(token: i32) -> Option<i64> {
    match token {
        M::VLIST => Some(3),
        M::TLIST => Some(2),
        M::CLIST => Some(1),
        _ => None,
    }
}

const FACET_1PV: [i32; 9] =
    [M::FACET, M::GFACET, M::TFACET, M::GTFACET, M::TTFACET, M::PTFACET, M::ZTFACET, M::ZGFACET, M::XTFACET];
const FACET_3PV: [i32; 3] = [M::FFACETTMAP, M::ZPFACETTMAP, M::ZXFACETTMAP];

/// MRGL_MATERIAL: everything but `flags` and the foliage word is 16.16 fixed point. `BinMaterial`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinMaterial {
    /// 1-based, in the order the model declares its materials.
    pub id: u32,
    pub flags: u32,
    pub reflectivity: f64,
    pub fresnel_bias: f64,
    pub fresnel_strength: f64,
    pub base_alpha: f64,
    pub spec_power: f64,
    pub emissive: f64,
    pub tint: [f64; 3],
    /// Low 16 bits of the foliage word.
    pub alpha_ref: u32,
    /// High 16 bits of the foliage word.
    pub translucency: u32,
}

/// MRGL_MATERIAL2. `normal_strength` is as stored; it is meaningful only with `mrglmat2::NORMALMAP`. `BinMaterial2`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinMaterial2 {
    pub flags2: u32,
    pub normal_strength: f64,
    pub reserved: Vec<i32>,
}

/// `BinFace`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinFace {
    pub opcode: i32,
    /// Byte offset of the facet record's opcode.
    pub offset: usize,
    /// Whether the record carries per-corner texture coordinates.
    pub mapped: bool,
    /// The current texture when the face was read, as written (up to its NUL); "" for none.
    pub texture_name: String,
    /// The record that set that texture: MRGL TEXTURE, TEXTURE64 or TEXTURECYCLE; `None` for none.
    pub texture_opcode: Option<i32>,
    /// MRGL_TEXTURECYCLE: every frame's texture name in order (the first is `texture_name`); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_frames: Option<Vec<String>>,
    /// MRGL_TEXTURECYCLE: how long each frame is shown, seconds (the record's 16.16 word at +0x10); absent without a
    /// cycle or when not above 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_frame_seconds: Option<f64>,
    /// MRGL_OPACITY in force, 0 to under 1, on the one mapped facet that is drawn by it (ZXFACETTMAP); absent when opaque.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// The current MRGL_COLOR, 0xRRGGBB (COLORREF bytes), when the face was read.
    pub solid_color: i32,
    /// Index into `materials` (MATFACET only), or `None`.
    pub material: Option<usize>,
    /// Index into `materials2` (MATFACET only), or `None`.
    pub material2: Option<usize>,
    /// The facet header's stored normal, raw.
    pub stored_normal: [i32; 3],
    /// The facet header's fourth word ("funk"), raw.
    pub magic: i32,
    /// Zero-based vertex indices.
    pub vertex_indices: Vec<i32>,
    /// Raw texture coordinates, 16.16 texels: over `BIN_UV_SCALE`, unbounded (the texture wraps); zeros for an unmapped face.
    pub u: Vec<i32>,
    pub v: Vec<i32>,
    /// Whether the file stored the indices one-based (and they were corrected).
    pub one_based: bool,
}

/// `BinModel["kind"]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BinKind {
    Mrgl,
    Animated,
    Lwo,
    Unknown,
}

/// `BinModel`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinModel {
    pub kind: BinKind,
    /// The first word, which identifies the kind.
    pub signature: Option<i32>,
    /// The leading MRGL_MAGNIFY power (mrgl) or the header's magnify word (animated), as stored.
    pub magnify: Option<i32>,
    /// Any later MRGL_MAGNIFY records' powers, in order.
    pub magnify_records: Vec<i32>,
    /// Whether the vertex count was readable and in range; without it no faces are read.
    pub vertex_list_valid: bool,
    /// Raw vertex words, three per vertex in file order. The engine shifts each right by one:
    /// (w0 >> 1, w1 >> 1, w2 >> 1) are (x, z, y) with z up.
    pub vertices: Vec<i32>,
    pub faces: Vec<BinFace>,
    pub materials: Vec<BinMaterial>,
    pub materials2: Vec<BinMaterial2>,
    /// ANIMATED_BIN: the frame models, as written (up to 16 bytes each).
    pub frame_names: Vec<String>,
    /// ANIMATED_BIN: how long one frame lasts, in seconds (the header's fourth word, 16.16), or `None`. The game
    /// runs the frames in a loop on its frame clock and joins them with a Catmull-Rom spline (MONSTER.EXE 0x431960).
    pub frame_seconds: Option<f64>,
    /// The MPHY record at the end of the file (Community Patch 4 beta 0.56), or `None`.
    pub physics: Option<BinPhysics>,
    /// The MCRU record at the end of the file, before any MPHY (Community Patch 4 beta 0.56), or `None`.
    pub crush: Option<BinCrush>,
    /// Whether the walk stopped before MRGL_EOL, and why.
    pub incomplete: bool,
    pub stop_reason: Option<String>,
    pub warnings: Vec<String>,
}

/// Parse a .BIN. `parseBin`.
///
/// An unreadable model is returned with `kind` or `stop_reason` saying so. The one failure is the TS library's:
/// a facet opcode in the file's last four bytes makes it read the corner count past the end, where its DataView
/// throws; that is `Err("RangeError")` here.
pub fn parse_bin(bytes: &[u8]) -> Result<BinModel, String> {
    let mut model = BinModel {
        kind: BinKind::Unknown,
        signature: None,
        magnify: None,
        magnify_records: Vec::new(),
        vertex_list_valid: false,
        vertices: Vec::new(),
        faces: Vec::new(),
        materials: Vec::new(),
        materials2: Vec::new(),
        frame_names: Vec::new(),
        frame_seconds: None,
        physics: None,
        crush: None,
        incomplete: false,
        stop_reason: None,
        warnings: Vec::new(),
    };
    if bytes.len() < 4 {
        return Ok(model);
    }
    let mut r = Reader { bytes, position: 0 };
    let signature = r.int()?;
    model.signature = Some(signature);
    if signature == SIGNATURE_LWO {
        model.kind = BinKind::Lwo;
        return Ok(model);
    }
    if signature == SIGNATURE_ANIMATED_BIN {
        read_animated(bytes, &mut model);
        return Ok(model);
    }
    if signature != M::MAGNIFY {
        return Ok(model);
    }
    model.kind = BinKind::Mrgl;
    if r.remaining() < 4 {
        return Ok(model);
    }
    model.magnify = Some(r.int()?);
    walk(&mut r, &mut model)?;
    model.physics = read_physics(bytes);
    model.crush = read_crush(bytes);
    Ok(model)
}

/// How a pushed prop of this model moves (docs/BIN.md, "MPHY"). `center_ft`: its centre of gravity in feet from the
/// model's origin (x, y up, z); `spin`: the factor on its inertias, 0.25 to 4.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinPhysics {
    pub center_ft: Option<[f64; 3]>,
    pub spin: Option<f64>,
}

const TAG_MPHY: i32 = 0x5948_504d;
const MPHY_MIN_BYTES: usize = 32;

fn word_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The bytes of the file's MPHY record, 0 without a sound one.
fn physics_size(bytes: &[u8]) -> usize {
    let (end, word) = (bytes.len(), |at: usize| word_at(bytes, at));
    if end < MPHY_MIN_BYTES + 4 || word(end - 4) != TAG_MPHY {
        return 0;
    }
    let size = usize::try_from(word(end - 8)).unwrap_or(0);
    if size < MPHY_MIN_BYTES || size % 4 != 0 || size > end - 4 {
        return 0;
    }
    if word(end - size - 4) == 0 && word(end - size) > 0 { size } else { 0 }
}

/// The MPHY record: the last thing in the file, found from its end. Before the tag is the record's size in bytes (the
/// tag's and its own words in it), and before the record a zero word, MRGL_EOL where nothing else was appended.
fn read_physics(bytes: &[u8]) -> Option<BinPhysics> {
    let size = physics_size(bytes);
    if size == 0 {
        return None;
    }
    let (at, word) = (bytes.len() - size, |at: usize| word_at(bytes, at));
    let flags = word(at + 4);
    let feet = |i: usize| f64::from(word(at + i * 4)) / 256.0;
    Some(BinPhysics {
        center_ft: (flags & 1 != 0).then(|| [feet(2), feet(3), feet(4)]),
        spin: (flags & 2 != 0).then(|| (f64::from(word(at + 20)) / 65536.0).clamp(0.25, 4.0)),
    })
}

/// A vehicle's crushed shape (docs/BIN.md, "MCRU"), in the model's own raw vertex words: where each of its `vertices`
/// is once the vehicle is flattened, three words each in the same order, and how high the flattened vehicle's hard part
/// stands (`sink`, a y word).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct BinCrush {
    pub sink: i32,
    pub vertices: Vec<i32>,
}

const TAG_MCRU: i32 = 0x5552_434d;
/// The record's words before its vertices and after them, in bytes, and a vertex's: x, y, z and a word nothing reads.
const MCRU_HEAD: usize = 32;
const MCRU_TAIL: usize = 12;
const MCRU_VERTEX: usize = 16;

/// The MCRU record: the last thing in the file but for an MPHY record. It ends with its size in bytes (from its first
/// word to its last), its tag and a zero word, and a zero word stands before it. It counts only with a plain model of
/// as many vertices as it has.
fn read_crush(bytes: &[u8]) -> Option<BinCrush> {
    let (end, word) = (bytes.len() - physics_size(bytes), |at: usize| word_at(bytes, at));
    if end < MCRU_HEAD + MCRU_TAIL + 4 || word(end - 4) != 0 || word(end - 8) != TAG_MCRU {
        return None;
    }
    let size = usize::try_from(word(end - 12)).ok()?;
    if size % 4 != 0 || size < MCRU_HEAD + MCRU_TAIL || size > end - 4 {
        return None;
    }
    let at = end - size;
    let count = usize::try_from(word(at + 28)).ok()?;
    if word(at - 4) != 0 || word(at) <= 0 || count < 3 || count * MCRU_VERTEX + MCRU_HEAD + MCRU_TAIL > size {
        return None;
    }
    // The model as the game takes it: MRGL_MAGNIFY, then the vertex list, all of it before the record.
    if word(0) != M::MAGNIFY || word(4) <= 0 || word(8) != 2 || word(16) != count as i32 || count * 12 + 20 >= at {
        return None;
    }
    let vertices = (0..count * 3).map(|k| word(at + MCRU_HEAD + k / 3 * MCRU_VERTEX + k % 3 * 4)).collect();
    Some(BinCrush { sink: word(at + 8), vertices })
}

/// An ANIMATED_BIN is a keyframe CONTROL file: it names the frame models, each a separate .BIN in the archive, and
/// the game cycles them in place (CTrackPODModel::GetAniName, TrackPOD/TrackPODModel.cpp:408-452):
///
/// - int[0] 0x00000020, int[2] the frame count, int[3] the time one frame lasts (16.16 seconds), int[4] and int[5]
///   0 in the file (the engine's clock and working model pointer), byte 24 onwards the frame names, 16 bytes each.
///
/// TrackPOD read int[3] as a magnify word, and `magnify` still returns it under that name.
fn read_animated(bytes: &[u8], model: &mut BinModel) {
    model.kind = BinKind::Animated;
    if bytes.len() < 12 {
        return;
    }
    let word = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    if bytes.len() >= 16 {
        let m = word(12);
        model.magnify = Some(m);
        model.frame_seconds = (m > 0).then(|| m as f64 / 65536.0);
    }
    let frame_count = word(8);
    if !(1..=4096).contains(&frame_count) {
        return;
    }
    let mut at = 24;
    for _ in 0..frame_count {
        if at + 16 > bytes.len() {
            break;
        }
        let name = fixed_string(bytes, at, 16);
        let name = crate::text::js_trim(&name);
        if !name.is_empty() {
            model.frame_names.push(name.to_string());
        }
        at += 16;
    }
}

fn walk(r: &mut Reader, model: &mut BinModel) -> Result<(), String> {
    // The MRGL_VLIST that follows the magnify record: opcode, slot, then the vertex count.
    r.skip(8);
    let vertex_count: i32 = if r.remaining() >= 4 { r.int()? } else { -1 };
    if !(0..=MAX_VERTICES).contains(&vertex_count) || r.remaining() < vertex_count as i64 * 12 {
        model.stop_reason = Some(format!("vertex count {vertex_count} is out of range"));
        model.incomplete = true;
        return Ok(());
    }
    model.vertex_list_valid = true;
    model.vertices = (0..vertex_count * 3).map(|_| r.int()).collect::<Result<_, _>>()?;

    let mut texture = String::new();
    let mut texture_opcode: Option<i32> = None;
    let mut texture_frames: Option<Vec<String>> = None;
    let mut texture_frame_seconds: Option<f64> = None;
    // The engine's 0 to 255 opacity (MTM2 MONSTER.EXE 0x64467c), kept from facet to facet.
    let mut opacity = 0xff;
    // Where each slot of the engine's vertex table is in `vertices`: itself, until a second vertex list writes over some.
    let mut slots: Option<Vec<i32>> = None;
    let mut solid_color = 0;
    let mut material: Option<usize> = None;
    let mut material2: Option<usize> = None;
    let stop = |model: &mut BinModel, reason: String, warning: Option<&str>| {
        if let Some(w) = warning {
            model.warnings.push(w.to_string());
        }
        model.incomplete = true;
        model.stop_reason = Some(reason);
        Ok(())
    };
    macro_rules! stop {
        ($reason:expr) => {
            return stop(model, String::from($reason), None)
        };
        ($reason:expr, $warning:expr) => {
            return stop(model, String::from($reason), Some($warning))
        };
    }

    while r.remaining() >= 4 {
        let offset = r.position;
        let token = r.int()?;
        match token {
            // The real terminator.
            M::EOL => return Ok(()),
            // A second vertex list; the first is part of the header. The engine transforms it into its vertex table from
            // the record's slot on (0x4ed910), over what was there, and the facets that follow draw the new points: MTM2's
            // HELI.BIN draws each of its two rotors so. The points go at the end of `vertices`, and later faces index
            // them there.
            M::VLIST => {
                if record_ints(token, r) <= 0 {
                    stop!(format!("record type {token} runs past the end of the file"));
                }
                let slot = r.int()?;
                let n = r.int()?;
                let words: Vec<i32> = (0..n as i64 * 3).map(|_| r.int()).collect::<Result<_, _>>()?;
                let base = (model.vertices.len() / 3) as i32;
                if slot < 0 || slot as i64 + n as i64 > MAX_VERTICES as i64 || base as i64 + n as i64 > MAX_VERTICES as i64 {
                    continue;
                }
                model.vertices.extend(words);
                let table = slots.get_or_insert_with(|| (0..vertex_count).collect());
                if table.len() < (slot + n) as usize {
                    table.resize((slot + n) as usize, -1);
                }
                for i in 0..n {
                    table[(slot + i) as usize] = base + i;
                }
            }
            M::OPACITY => {
                if r.remaining() < 4 {
                    stop!(format!("record type {token} runs past the end of the file"));
                }
                opacity = (r.int()? >> 8).clamp(0, 0xff);
            }
            M::OUTLINE => {
                let ints = record_ints(token, r);
                if ints <= 0 {
                    stop!(format!("record type {token} runs past the end of the file"));
                }
                r.skip((ints - 1) * 4);
            }
            M::ILIST => {
                if r.remaining() < 8 {
                    stop!("truncated MRGL_ILIST");
                }
                r.skip(8);
                if vertex_count < 1 || r.remaining() < vertex_count as i64 * 12 {
                    stop!("truncated MRGL_ILIST");
                }
                r.skip(vertex_count as i64 * 12);
            }
            M::TLIST => {
                if r.remaining() < 8 {
                    stop!("truncated MRGL_TLIST");
                }
                r.skip(4);
                let n = r.int()?;
                if !(0..=4096).contains(&n) || r.remaining() < n as i64 * 8 {
                    stop!("truncated MRGL_TLIST");
                }
                r.skip(n as i64 * 8);
            }
            M::TEXTURE => {
                if r.remaining() < 20 {
                    stop!("truncated MRGL_TEXTURE");
                }
                r.skip(4); // slot
                texture = r.string(16);
                texture_opcode = Some(token);
                texture_frames = None;
            }
            // MRGL_TEXTURE with a 64-byte name. It carries the name, so it is parsed, not strided.
            M::TEXTURE64 => {
                if r.remaining() < 68 {
                    stop!("truncated MRGL_TEXTURE64", "Truncated MRGL_TEXTURE64 record");
                }
                r.skip(4); // slot
                texture = r.string(64);
                texture_opcode = Some(token);
                texture_frames = None;
            }
            // A state change selecting the current material; its flags decide how every MATFACET after it is shaded.
            M::MATERIAL => {
                if r.remaining() < 44 {
                    stop!("truncated MRGL_MATERIAL", "Truncated MRGL_MATERIAL record");
                }
                let id = model.materials.len() as u32 + 1;
                model.materials.push(read_material(r, id)?);
                material = Some(model.materials.len() - 1);
            }
            M::MATERIAL2 => {
                if r.remaining() < 28 {
                    stop!("truncated MRGL_MATERIAL2", "Truncated MRGL_MATERIAL2 record");
                }
                model.materials2.push(read_material2(r)?);
                material2 = Some(model.materials2.len() - 1);
            }
            M::TEXTURECYCLE => {
                if r.remaining() < 24 {
                    stop!("truncated MRGL_TEXTURECYCLE");
                }
                r.skip(4);
                let num = r.int()?;
                // The frame shown and its clock are the engine's own (0 in the file); between them, the time one frame lasts.
                r.skip(4);
                let frame_time = r.int()?;
                r.skip(8);
                texture_frame_seconds = (frame_time > 0).then(|| frame_time as f64 / 65536.0);
                if !(0..=1024).contains(&num) {
                    stop!("implausible MRGL_TEXTURECYCLE count");
                }
                // The frames' names, 32 bytes each; the first is the texture in effect.
                if r.remaining() >= num as i64 * 32 {
                    let mut frames = Vec::new();
                    for i in 0..num {
                        let name = r.string(32);
                        if i == 0 {
                            texture = name.clone();
                            texture_opcode = Some(token);
                        }
                        frames.push(name);
                    }
                    texture_frames = Some(frames);
                } else if r.remaining() >= num as i64 * 8 {
                    r.skip(num as i64 * 8);
                } else {
                    stop!("truncated MRGL_TEXTURECYCLE");
                }
            }
            // Face colour (a COLORREF) for the flat 0x19 faces that follow. It must NOT clear the active texture;
            // this deliberately diverges from Traxx, whose MRGL_COLOR arm clears currtexturename.
            M::COLOR => {
                if r.remaining() < 4 {
                    stop!("truncated MRGL_COLOR");
                }
                solid_color = r.int()? & 0x00ff_ffff;
            }
            M::ORDER => {
                if r.remaining() < 24 {
                    stop!("truncated MRGL_ORDER");
                }
                r.skip(24);
            }
            M::JUMP => {
                if r.remaining() < 4 {
                    stop!("truncated MRGL_JUMP");
                }
                r.skip(4);
            }
            M::MAGNIFY => {
                if r.remaining() < 4 {
                    stop!("truncated MRGL_MAGNIFY");
                }
                model.magnify_records.push(r.int()?);
            }
            M::ZBUFFERPOLY => {
                if r.remaining() < 8 {
                    stop!("truncated MRGL_ZBUFFERPOLY");
                }
                r.skip(8);
            }
            M::CLIST => {
                if r.remaining() < 8 {
                    stop!("truncated MRGL_CLIST");
                }
                r.skip(4);
                let n = r.int()?;
                if !(0..=MAX_VERTICES).contains(&n) || r.remaining() < n as i64 * 4 {
                    stop!("truncated MRGL_CLIST");
                }
                r.skip(n as i64 * 4);
            }
            _ => {
                let mapped = BIN_MAPPED_FACETS.contains(&token);
                if mapped || BIN_UNMAPPED_FACETS.contains(&token) {
                    let is_mat = token == M::MATFACET;
                    let state = FaceState {
                        texture_name: &texture,
                        texture_opcode,
                        solid_color,
                        material: if is_mat { material } else { None },
                        material2: if is_mat { material2 } else { None },
                    };
                    let count = slots.as_ref().map_or(vertex_count, |s| s.len() as i32);
                    let face = read_face(r, token, offset, mapped, state, count)?;
                    // The see-through facets draw opaque and put the opacity back (0x4f2610, 0x4ef480).
                    if token == M::UZFACETTTMAP || token == M::TTFACET {
                        opacity = 0xff;
                    }
                    if let Some(mut face) = face {
                        if let Some(table) = &slots {
                            for i in &mut face.vertex_indices {
                                *i = table[*i as usize];
                            }
                            if face.vertex_indices.iter().any(|&i| i < 0) {
                                continue;
                            }
                        }
                        if let Some(frames) = texture_frames.as_ref().filter(|f| f.len() > 1) {
                            face.texture_frames = Some(frames.clone());
                            face.texture_frame_seconds = texture_frame_seconds;
                        }
                        if token == M::ZXFACETTMAP && opacity < 0xff {
                            face.opacity = Some(opacity as f64 / 255.0);
                        }
                        model.faces.push(face);
                    }
                    continue;
                }
                // Anything else is still, mostly, a record whose length the engine knows: step over it. Only an
                // opcode with no stride anywhere is unwalkable, and that alone stops the walk.
                let ints = record_ints(token, r);
                if ints > 0 {
                    r.skip((ints - 1) * 4);
                    continue;
                }
                if ints == 0 {
                    stop!(format!("record type {token} runs past the end of the file"));
                }
                stop!(format!("unknown record type {token}"));
            }
        }
    }
    Ok(())
}

struct FaceState<'a> {
    texture_name: &'a str,
    texture_opcode: Option<i32>,
    solid_color: i32,
    material: Option<usize>,
    material2: Option<usize>,
}

/// A facet: the corner count, a 16-byte header (stored normal x, y, z and a fourth word), then per corner an index,
/// or an index and u and v. A face whose count is implausible or runs past the file consumes only its count word;
/// one whose indices fit neither zero- nor one-based numbering is consumed and dropped.
fn read_face(
    r: &mut Reader,
    opcode: i32,
    offset: usize,
    mapped: bool,
    state: FaceState,
    vertex_count: i32,
) -> Result<Option<BinFace>, String> {
    if vertex_count < 1 {
        return Ok(None);
    }
    let n = r.int()?;
    if !(3..=MAX_CORNERS_PER_FACE).contains(&n) || r.remaining() < 16 + n as i64 * if mapped { 12 } else { 4 } {
        return Ok(None);
    }
    let stored_normal = [r.int()?, r.int()?, r.int()?];
    let magic = r.int()?;
    let n = n as usize;
    let (mut vertex_indices, mut u, mut v) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for _ in 0..n {
        vertex_indices.push(r.int()?);
        u.push(if mapped { r.int()? } else { 0 });
        v.push(if mapped { r.int()? } else { 0 });
    }
    let count = vertex_count as i64;
    let mut one_based = false;
    if !vertex_indices.iter().all(|&i| i >= 0 && (i as i64) < count) {
        if !vertex_indices.iter().all(|&i| i >= 1 && (i as i64 - 1) < count) {
            return Ok(None);
        }
        for i in &mut vertex_indices {
            *i -= 1;
        }
        one_based = true;
    }
    Ok(Some(BinFace {
        opcode,
        offset,
        mapped,
        texture_name: state.texture_name.to_string(),
        texture_opcode: state.texture_opcode,
        texture_frames: None,
        texture_frame_seconds: None,
        opacity: None,
        solid_color: state.solid_color,
        material: state.material,
        material2: state.material2,
        stored_normal,
        magic,
        vertex_indices,
        u,
        v,
        one_based,
    }))
}

fn read_material(r: &mut Reader, id: u32) -> Result<BinMaterial, String> {
    let flags = r.int()? as u32;
    let mut fixed = || r.int().map(fixed16);
    let reflectivity = fixed()?;
    let fresnel_bias = fixed()?;
    let fresnel_strength = fixed()?;
    let base_alpha = fixed()?;
    let spec_power = fixed()?;
    let emissive = fixed()?;
    let tint = [fixed()?, fixed()?, fixed()?];
    let foliage = r.int()? as u32;
    Ok(BinMaterial {
        id,
        flags,
        reflectivity,
        fresnel_bias,
        fresnel_strength,
        base_alpha,
        spec_power,
        emissive,
        tint,
        alpha_ref: foliage & 0xffff,
        translucency: foliage >> 16,
    })
}

fn read_material2(r: &mut Reader) -> Result<BinMaterial2, String> {
    let flags2 = r.int()? as u32;
    let normal_strength = fixed16(r.int()?);
    let reserved = (0..5).map(|_| r.int()).collect::<Result<_, _>>()?;
    Ok(BinMaterial2 { flags2, normal_strength, reserved })
}

fn fixed16(value: i32) -> f64 {
    value as f64 / 65536.0
}

/// A record's total length in ints (opcode included), 0 when it runs past the end, -1 when unknown.
fn record_ints(token: i32, r: &Reader) -> i64 {
    let avail = 1 + r.remaining().div_euclid(4);
    let word = |i: i64| r.peek_int(r.position as i64 + (i - 1) * 4);

    if let Some(fixed) = fixed_ints(token) {
        return if avail < fixed { 0 } else { fixed };
    }
    if let Some(per3) = counted3(token) {
        if avail < 3 {
            return 0;
        }
        // Bounded via `avail` so a hostile count cannot overflow the test meant to catch it.
        return match word(2) {
            Some(n) if n >= 0 && (n as i64) <= (avail - 3).div_euclid(per3) => 3 + n as i64 * per3,
            _ => 0,
        };
    }
    if token == M::OUTLINE {
        if avail < 2 {
            return 0;
        }
        return match word(1) {
            Some(n) if n >= 0 && (n as i64) <= avail - 2 => 2 + n as i64,
            _ => 0,
        };
    }
    let three = FACET_3PV.contains(&token);
    if three || FACET_1PV.contains(&token) {
        if avail < 6 {
            return 0;
        }
        let per = if three { 3 } else { 1 };
        return match word(1) {
            Some(n) if n >= 0 && (n as i64) <= (avail - 6).div_euclid(per) => 6 + n as i64 * per,
            _ => 0,
        };
    }
    -1
}

/// The text of a NUL-terminated field of `width` bytes at `offset` (windows-1252), clipped at the end of the data.
fn fixed_string(bytes: &[u8], offset: usize, width: usize) -> String {
    let start = offset.min(bytes.len());
    let field = &bytes[start..(offset + width).min(bytes.len())];
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    crate::text::decode_latin1(&field[..end])
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl Reader<'_> {
    /// Bytes left; negative once a skip has run past the end, as the TS reader's position can.
    fn remaining(&self) -> i64 {
        self.bytes.len() as i64 - self.position as i64
    }

    /// The next int32; past the end the TS DataView throws a RangeError.
    fn int(&mut self) -> Result<i32, String> {
        let v = self.peek_int(self.position as i64).ok_or("RangeError")?;
        self.position += 4;
        Ok(v)
    }

    fn peek_int(&self, at: i64) -> Option<i32> {
        if at < 0 || at + 4 > self.bytes.len() as i64 {
            return None;
        }
        let at = at as usize;
        Some(i32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap()))
    }

    fn skip(&mut self, n: i64) {
        self.position = (self.position as i64 + n) as usize;
    }

    fn string(&mut self, width: usize) -> String {
        let value = fixed_string(self.bytes, self.position, width);
        self.position += width;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bin(tail: &[i32]) -> Vec<u8> {
        // MAGNIFY, an empty vertex list, EOL, then what is appended.
        [20, 65536, 2, 0, 0, 0].iter().chain(tail).flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn the_mphy_record() {
        let record = |flags, spin| [1, flags, 256, -512, 128, spin, 32, TAG_MPHY];
        let read = |tail: &[i32]| parse_bin(&bin(tail)).unwrap().physics;
        let at = Some([1.0, -2.0, 0.5]);
        assert_eq!(read(&record(3, 131072)), Some(BinPhysics { center_ft: at, spin: Some(2.0) }));
        assert_eq!(read(&record(2, 65536 * 9)), Some(BinPhysics { center_ft: None, spin: Some(4.0) }));
        assert_eq!(read(&record(1, 131072)), Some(BinPhysics { center_ft: at, spin: None }));
        assert_eq!(read(&[]), None);
        let mut wrong = record(3, 65536);
        wrong[6] = 30;
        assert_eq!(read(&wrong), None);
        let mut after = vec![5];
        after.extend(record(3, 65536));
        assert_eq!(read(&after), None);
    }

    #[test]
    fn the_mcru_record() {
        let model = |tail: &[i32]| -> Vec<u8> {
            [20, 65536, 2, 0, 3, 0, 0, 0, 512, 0, 0, 0, 1024, 0, 0].iter().chain(tail).flat_map(|w| w.to_le_bytes()).collect()
        };
        let record = |version, count, size, end| {
            vec![version, 0, 256, 0, 0, 0, 0, count, 1, 2, 3, 99, 512, 0, 4, 99, 0, 300, 5, 99, size, TAG_MCRU, end]
        };
        let read = |tail: &[i32]| parse_bin(&model(tail)).unwrap().crush;
        let crush = Some(BinCrush { sink: 256, vertices: vec![1, 2, 3, 512, 0, 4, 0, 300, 5] });
        assert_eq!(read(&record(1, 3, 92, 0)), crush);
        let mut both = record(1, 3, 92, 0);
        both.extend([1, 2, 0, 0, 0, 65536, 32, TAG_MPHY]);
        assert_eq!(read(&both), crush);
        assert_eq!(parse_bin(&model(&both)).unwrap().physics.unwrap().spin, Some(1.0));
        assert_eq!(read(&[]), None);
        for wrong in [record(0, 3, 92, 0), record(1, 4, 92, 0), record(1, 2, 92, 0), record(1, 3, 88, 0), record(1, 3, 4000, 0), record(1, 3, 92, 7)] {
            assert_eq!(read(&wrong), None);
        }
    }
}
