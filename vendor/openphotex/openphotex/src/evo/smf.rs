//! Ports `src/evo/smf.ts`: the 4x4 Evolution .SMF static model ("C3DModel", file versions 1 to 4).
//!
//! Read as a counted state machine: every count and face index is checked. The model is returned as the file states
//! it: Evo's axes (Y up, feet), the file's winding, V as written (top-down), every animation frame, numbers as the
//! f64 the text denotes.

use super::text::split_evo_lines;
use crate::js::{parse_float, parse_int};
use crate::text::js_trim;
use serde::Serialize;

const SMF_MAGIC: &str = "C3DModel";
const MAX_OBJECTS: f64 = 4096.0;
const MAX_VERTICES: f64 = (1u32 << 20) as f64;
const MAX_FACES: f64 = (1u32 << 20) as f64;

/// One animation frame of a group. `SmfFrame`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SmfFrame {
    /// x, y (up), z per vertex.
    pub positions: Vec<f64>,
    pub normals: Vec<f64>,
    /// u, v per vertex; v runs top-down.
    pub uvs: Vec<f64>,
}

/// A group's material line. `SmfMaterial`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmfMaterial {
    /// The comma-separated fields, trimmed.
    pub fields: Vec<String>,
    /// Fields 0..2, lighting scalars (not named: their reading is not confirmed).
    pub scalars: [f64; 3],
    pub transparent: bool,
    pub reflective: bool,
    /// Field 5 as written (see `smf_texture_reference`).
    pub texture_name: String,
    /// The Evo 2 "v1" bump-material form.
    pub bump_form: bool,
    pub bump_texture_name: Option<String>,
}

/// One group (object). `SmfGroup`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmfGroup {
    pub name: String,
    pub visible: bool,
    pub object_version: f64,
    pub object_info: String,
    pub vertex_count: usize,
    pub frame_count: usize,
    pub face_count: usize,
    /// A reduced-detail track group (OPAQUEL, TRANSPL).
    pub lod_group: bool,
    pub material: SmfMaterial,
    pub frames: Vec<SmfFrame>,
    /// Valid faces, three vertex indices each, in the file's winding.
    pub indices: Vec<u32>,
}

/// A parsed .SMF. `SmfModel`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmfModel {
    pub file_version: f64,
    pub lod_enabled: bool,
    pub lod_switch_height: f64,
    pub groups: Vec<SmfGroup>,
    pub warnings: Vec<String>,
}

/// True when the bytes begin with the C3DModel magic. `isSmfModel`.
pub fn is_smf_model(bytes: &[u8]) -> bool {
    bytes.starts_with(SMF_MAGIC.as_bytes())
}

fn int(v: Option<&str>) -> f64 {
    let n = parse_int(js_trim(v.unwrap_or("")));
    if n.is_finite() { n } else { 0.0 }
}

fn float(v: Option<&str>) -> f64 {
    let n = parse_float(js_trim(v.unwrap_or("")));
    if n.is_finite() { n } else { 0.0 }
}

fn lod_group(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == "opaquel" || n == "transpl"
}

/// Parse an .SMF. `Err` (the message) when it is not a C3DModel, has an unsupported version, implausible counts or
/// ends inside a vertex or face block. `parseSmf`.
pub fn parse_smf(bytes: &[u8], source_name: &str) -> Result<SmfModel, String> {
    let lines = split_evo_lines(bytes);
    let mut cursor = 0usize;
    let mut warnings = Vec::new();
    let next = |c: &mut usize| -> Option<String> {
        let l = lines.get(*c).map(|l| js_trim(l).to_string());
        if l.is_some() {
            *c += 1;
        }
        l
    };
    if next(&mut cursor).as_deref() != Some(SMF_MAGIC) {
        return Err(format!("{source_name}: not a C3DModel"));
    }
    let file_version = int(next(&mut cursor).as_deref());
    if !(1.0..=4.0).contains(&file_version) {
        return Err(format!("{source_name}: unsupported .SMF version {}", crate::js::number_to_string(file_version)));
    }
    let object_count = int(next(&mut cursor).as_deref());
    if !(0.0..=MAX_OBJECTS).contains(&object_count) {
        return Err(format!("{source_name}: implausible object count {}", crate::js::number_to_string(object_count)));
    }
    let (mut lod_enabled, mut lod_switch_height) = (false, 0.0);
    if file_version >= 4.0 {
        let l = next(&mut cursor).unwrap_or_default();
        let parts: Vec<&str> = l.split(',').collect();
        lod_enabled = js_trim(parts.first().copied().unwrap_or("0")) != "0";
        lod_switch_height = float(parts.get(1).copied());
    }
    let object_count = object_count as usize;
    let mut groups = Vec::new();
    for o in 0..object_count {
        let Some(name) = next(&mut cursor) else {
            warnings.push(format!("ran out of lines at group {} of {object_count}", o + 1));
            break;
        };
        let visible = if file_version >= 2.0 { next(&mut cursor).as_deref() != Some("0") } else { true };
        let object_version = int(next(&mut cursor).as_deref());
        let counts_line = next(&mut cursor).unwrap_or_default();
        let counts: Vec<&str> = counts_line.split(',').collect();
        let vertex_count = int(counts.first().copied());
        let frame_count = int(counts.get(1).copied()).max(1.0);
        let face_count = int(counts.get(2).copied());
        let object_info = counts.get(3).map(|c| js_trim(c).to_string()).unwrap_or_default();
        if !(0.0..=MAX_VERTICES).contains(&vertex_count) || !(0.0..=MAX_FACES).contains(&face_count) {
            return Err(format!(
                "{source_name}: implausible counts in group \"{name}\" ({} verts, {} faces)",
                crate::js::number_to_string(vertex_count),
                crate::js::number_to_string(face_count)
            ));
        }
        let (vertex_count, face_count, frame_count) = (vertex_count as usize, face_count as usize, frame_count as usize);
        let bump_form = lines.get(cursor).map(|l| js_trim(l) == "v1").unwrap_or(false);
        if bump_form {
            cursor += 1;
        }
        let fields: Vec<String> =
            next(&mut cursor).unwrap_or_default().split(',').map(|f| js_trim(f).to_string()).collect();
        let bump_texture_name = if bump_form { Some(next(&mut cursor).unwrap_or_default()) } else { None };

        let mut frames = Vec::with_capacity(frame_count.min(4096));
        for _ in 0..frame_count {
            let mut positions = vec![0.0; vertex_count * 3];
            let mut normals = vec![0.0; vertex_count * 3];
            let mut uvs = vec![0.0; vertex_count * 2];
            for v in 0..vertex_count {
                let Some(l) = next(&mut cursor) else {
                    return Err(format!("{source_name}: truncated vertex block in \"{name}\""));
                };
                let p: Vec<&str> = l.split(',').collect();
                let f = |k: usize| float(p.get(k).copied());
                positions[v * 3] = f(0);
                positions[v * 3 + 1] = f(1);
                positions[v * 3 + 2] = f(2);
                normals[v * 3] = f(3);
                normals[v * 3 + 1] = f(4);
                normals[v * 3 + 2] = f(5);
                uvs[v * 2] = f(6);
                uvs[v * 2 + 1] = f(7);
            }
            frames.push(SmfFrame { positions, normals, uvs });
        }
        let mut indices = Vec::with_capacity(face_count * 3);
        for f in 0..face_count {
            let Some(l) = next(&mut cursor) else {
                return Err(format!("{source_name}: truncated face block in \"{name}\""));
            };
            let p: Vec<&str> = l.split(',').collect();
            let idx = [int(p.first().copied()), int(p.get(1).copied()), int(p.get(2).copied())];
            if idx.iter().any(|&i| i < 0.0 || i >= vertex_count as f64) {
                warnings.push(format!("\"{name}\" face {f} indexes outside its {vertex_count} vertices"));
                continue;
            }
            indices.extend(idx.iter().map(|&i| i as u32));
        }
        let field = |k: usize| fields.get(k).map(String::as_str);
        groups.push(SmfGroup {
            lod_group: lod_group(&name),
            visible,
            object_version,
            object_info,
            vertex_count,
            frame_count,
            face_count,
            material: SmfMaterial {
                scalars: [float(field(0)), float(field(1)), float(field(2))],
                transparent: field(3).unwrap_or("0") != "0",
                reflective: field(4).unwrap_or("0") != "0",
                texture_name: field(5).unwrap_or("").to_string(),
                bump_form,
                bump_texture_name,
                fields: fields.clone(),
            },
            frames,
            indices,
            name,
        });
    }
    Ok(SmfModel { file_version, lod_enabled, lod_switch_height, groups, warnings })
}

/// A material's texture reference as an upper-case file name, or `None` for none (empty, NULL, NULL.RAW,
/// NULL.TIF). Quotes are removed. `smfTextureReference`.
pub fn smf_texture_reference(field: Option<&str>) -> Option<String> {
    let name = js_trim(&field.unwrap_or("").replace('"', "")).to_uppercase();
    (!name.is_empty() && name != "NULL" && name != "NULL.RAW" && name != "NULL.TIF").then_some(name)
}
