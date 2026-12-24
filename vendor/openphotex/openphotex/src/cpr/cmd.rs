//! Ports `src/cpr/cmd.ts`: the CART Precision Racing .CMD text high-detail car model.
//!
//! Numbers are fixed point: positions and centres 1/256 ft, normals 1/65536, texture coordinates over 2^24 (a 256-texel square, as a .BIN's)
//! with V top-down. Native axes X lateral, Y up, Z forward; `lowDetailCenterZ` seats the model on its low-detail
//! counterpart. The file's own numbers are returned; scaling, axes and triangulation are the consumer's.

use crate::js::number;
use crate::text::{decode_latin1, js_trim};
use crate::truck::common::Vec3;
use serde::Serialize;

pub const CMD_POSITION_SCALE: f64 = 1.0 / 256.0;
pub const CMD_NORMAL_SCALE: f64 = 1.0 / 65536.0;
pub const CMD_UV_SCALE: f64 = 0x1000000 as f64;
/// The face type every stock car uses.
pub const CMD_FACE_TYPE: f64 = 0x29 as f64;

/// A face corner. `CmdCorner`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdCorner {
    pub vertex_index: usize,
    pub u: f64,
    pub v: f64,
}

/// A face. `CmdFace`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CmdFace {
    #[serde(rename = "type")]
    pub face_type: f64,
    /// The four-value plane line, as written.
    pub plane: Vec<f64>,
    pub corners: Vec<CmdCorner>,
}

/// A part. `CmdPart`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdPart {
    pub name: String,
    pub vertex_count: usize,
    pub face_count: usize,
    pub center: Vec3,
    pub angle: Vec3,
    /// x, y, z per vertex, relative to `center`, fixed point.
    pub vertices: Vec<f64>,
    pub normals: Vec<f64>,
    pub faces: Vec<CmdFace>,
}

/// A parsed .CMD. `CmdModel`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdModel {
    pub display_name: String,
    pub low_detail_name: String,
    pub low_detail_center_z: f64,
    /// A .RAW texture file name.
    pub texture_name: String,
    pub parts: Vec<CmdPart>,
    pub warnings: Vec<String>,
}

struct Cursor<'a> {
    lines: Vec<String>,
    index: usize,
    source: &'a str,
}

impl Cursor<'_> {
    fn done(&self) -> bool {
        self.index >= self.lines.len()
    }
    fn error(&self, message: &str) -> String {
        format!("{}: {message} near line {}", self.source, self.index + 1)
    }
    fn read(&mut self, label: &str) -> Result<String, String> {
        if self.done() {
            return Err(self.error(&format!("Missing {label}")));
        }
        self.index += 1;
        Ok(self.lines[self.index - 1].clone())
    }
    fn expect(&mut self, label: &str) -> Result<(), String> {
        let actual = self.read(label)?;
        if actual != label {
            return Err(self.error(&format!("Expected {label}, found {actual}")));
        }
        Ok(())
    }
    fn number(&mut self, label: &str) -> Result<f64, String> {
        let v = number(&self.read(label)?);
        if !v.is_finite() {
            return Err(self.error(&format!("Invalid {label}")));
        }
        Ok(v)
    }
    fn count(&mut self, label: &str) -> Result<usize, String> {
        let v = self.number(label)?;
        if v.fract() != 0.0 || !(0.0..=200000.0).contains(&v) {
            return Err(self.error(&format!("Invalid {label}: {}", crate::js::number_to_string(v))));
        }
        Ok(v as usize)
    }
    fn tuple(&mut self, length: usize, label: &str) -> Result<Vec<f64>, String> {
        let values: Vec<f64> = self.read(label)?.split(',').map(number).collect();
        if values.len() != length || values.iter().any(|v| !v.is_finite()) {
            return Err(self.error(&format!("Invalid {label}")));
        }
        Ok(values)
    }
    fn vec3(&mut self, label: &str) -> Result<Vec3, String> {
        let v = self.tuple(3, label)?;
        Ok(Vec3 { x: v[0], y: v[1], z: v[2] })
    }
    fn vec3_array(&mut self, count: usize, label: &str) -> Result<Vec<f64>, String> {
        let mut out = Vec::with_capacity(count * 3);
        for i in 0..count {
            out.extend(self.tuple(3, &format!("{label} {}", i + 1))?);
        }
        Ok(out)
    }
}

/// Parse a .CMD (bytes as `TextDecoder("latin1")` reads them). `Err` names the line of a missing or invalid label,
/// count, number, corner count or vertex index. `parseCprCmd`.
pub fn parse_cpr_cmd(input: &[u8], source_name: &str) -> Result<CmdModel, String> {
    parse_cpr_cmd_text(&decode_latin1(input), source_name)
}

/// `parseCprCmd` for text.
pub fn parse_cpr_cmd_text(text: &str, source_name: &str) -> Result<CmdModel, String> {
    let cleaned: String = text.chars().filter(|&c| c != '\u{0}' && c != '\u{1a}').collect();
    let lines = cleaned
        .split('\n')
        .map(|l| js_trim(l.strip_suffix('\r').unwrap_or(l)).to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let mut c = Cursor { lines, index: 0, source: source_name };
    c.expect("name")?;
    let display_name = c.read("model name")?;
    c.expect("lowDetailName")?;
    let low_detail_name = c.read("low-detail model name")?;
    c.expect("lowDetailCenterZ")?;
    let low_detail_center_z = c.number("low-detail center Z")?;
    c.expect("material")?;
    let texture_name = c.read("material name")?;
    let mut model = CmdModel { display_name, low_detail_name, low_detail_center_z, texture_name, parts: Vec::new(), warnings: Vec::new() };
    while !c.done() {
        c.expect("partName")?;
        let name = c.read("part name")?;
        c.expect("vertexCount")?;
        let vertex_count = c.count("vertex count")?;
        c.expect("faceCount")?;
        let face_count = c.count("face count")?;
        c.expect("center")?;
        let center = c.vec3("part center")?;
        c.expect("angle")?;
        let angle = c.vec3("part angle")?;
        c.expect("vertexList")?;
        let vertices = c.vec3_array(vertex_count, "vertex")?;
        c.expect("normalList")?;
        let normals = c.vec3_array(vertex_count, "normal")?;
        c.expect("faceList")?;
        let mut faces = Vec::with_capacity(face_count);
        for face in 0..face_count {
            let head = c.tuple(2, &format!("face {} header", face + 1))?;
            let plane = c.tuple(4, &format!("face {} plane", face + 1))?;
            let (face_type, corner_count) = (head[0], head[1]);
            if corner_count.fract() != 0.0 || !(3.0..=256.0).contains(&corner_count) {
                return Err(c.error(&format!(
                    "Invalid corner count {} in part {name}",
                    crate::js::number_to_string(corner_count)
                )));
            }
            let mut corners = Vec::new();
            for _ in 0..corner_count as usize {
                let t = c.tuple(3, &format!("face {} corner", face + 1))?;
                if t[0].fract() != 0.0 || t[0] < 0.0 || t[0] >= vertex_count as f64 {
                    return Err(c.error(&format!("Invalid vertex index {} in part {name}", crate::js::number_to_string(t[0]))));
                }
                corners.push(CmdCorner { vertex_index: t[0] as usize, u: t[1], v: t[2] });
            }
            faces.push(CmdFace { face_type, plane, corners });
            let warning = format!("Unsupported CMD face type {}.", crate::js::number_to_string(face_type));
            if face_type != CMD_FACE_TYPE && !model.warnings.contains(&warning) {
                model.warnings.push(warning);
            }
        }
        if angle.x != 0.0 || angle.y != 0.0 || angle.z != 0.0 {
            model.warnings.push(format!("Part {name} has a non-zero angle; its rotation convention is not yet known."));
        }
        model.parts.push(CmdPart { name, vertex_count, face_count, center, angle, vertices, normals, faces });
    }
    Ok(model)
}

/// The two wing packages a CMD may carry. `cmdWingPackages`' result.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdWingPackages {
    pub road_course: Vec<String>,
    pub speedway: Vec<String>,
}

/// The parts of each wing package, or `None` when the model carries no alternate package. `cmdWingPackages`.
pub fn cmd_wing_packages<'a>(part_names: impl IntoIterator<Item = &'a str>) -> Option<CmdWingPackages> {
    let names: std::collections::HashSet<&str> = part_names.into_iter().collect();
    let pairs: Vec<(&str, &str)> = [("LFWING", "LFWING1"), ("RFWING", "RFWING1"), ("RWING", "RWING1")]
        .into_iter()
        .filter(|(p, a)| names.contains(p) && names.contains(a))
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let mut speedway: Vec<String> = pairs.iter().map(|(_, a)| a.to_string()).collect();
    if names.contains("SPDFIN") {
        speedway.push("SPDFIN".into());
    }
    Some(CmdWingPackages { road_course: pairs.iter().map(|(p, _)| p.to_string()).collect(), speedway })
}

/// Corner-index triples for a face whose corner positions are `points`: a triangle as is, a quad split along the
/// diagonal whose two triangles face the same way (the larger area on a tie), more corners fanned from 0. Fewer
/// than three corners give none (the TS throws a RangeError for zero or one corner). `cmdFaceTriangles`.
pub fn cmd_face_triangles(points: &[Vec3]) -> Vec<[usize; 3]> {
    match points.len() {
        0..=2 => Vec::new(),
        3 => vec![[0, 1, 2]],
        4 => {
            let a = [[0, 1, 2], [0, 2, 3]];
            let b = [[0, 1, 3], [1, 2, 3]];
            if score_split(points, &a) >= score_split(points, &b) { a.to_vec() } else { b.to_vec() }
        }
        n => (0..n - 2).map(|i| [0, i + 1, i + 2]).collect(),
    }
}

fn score_split(points: &[Vec3], triangles: &[[usize; 3]; 2]) -> f64 {
    let mut normals = Vec::new();
    let mut area = 0.0;
    for &[i0, i1, i2] in triangles {
        let (a, b, c) = (points[i0], points[i1], points[i2]);
        let (abx, aby, abz) = (b.x - a.x, b.y - a.y, b.z - a.z);
        let (acx, acy, acz) = (c.x - a.x, c.y - a.y, c.z - a.z);
        let cross = [aby * acz - abz * acy, abz * acx - abx * acz, abx * acy - aby * acx];
        let length = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
        if !length.is_finite() || length < 1e-8 {
            return f64::NEG_INFINITY;
        }
        normals.push([cross[0] / length, cross[1] / length, cross[2] / length]);
        area += length;
    }
    let dot = normals[0][0] * normals[1][0] + normals[0][1] * normals[1][1] + normals[0][2] * normals[1][2];
    dot * 100000.0 + area
}
