//! `.BIN` models as meshes in the scene frame (feet, z mirrored). Ports OpenMTM2 `src/worker/models.js`
//! (`decodeModel`, `binScale`, `fanTriangles`, `collisionSoupOfModel`), `src/shared/smooth-normals.js`
//! (`smoothNormals`) and `src/worker/keyframes.js` (`resolveKeyframeModel`, `keyframeMorphs`). Pure.
//!
//! A vertex is three words in the game frame, each `(word >> 1) / 128` feet at magnify 65536. Faces are fans, each
//! triangle emitted reversed for the mirror; triangles are grouped by what one material draws. Normals are smoothed
//! across the whole model (60 degree crease).
//!
//! Departure: a BIN that OpenPhotex cannot walk to the end (its `Err`) is no model here, where the JS build would
//! throw; the track then lists it as missing.

use crate::render_data::{Bounds, Keyframe, Model, ModelCrushed, ModelMesh};
use openphotex::model::bin::{mrglmat, parse_bin, BinKind, BinMaterial, BIN_UV_SCALE};
use std::collections::HashMap;

const CUTOUT_FACE_TYPES: [i32; 3] = [0x11, 0x33, SEE_THROUGH_FACE_TYPE];
/// MRGL_ZXFACETTMAP: drawn at the opacity in force; the engine culls by the stored normal, so one with none is seen from
/// both sides (the helicopter's rotors; MONSTER_EXE_ANALYSIS.md 8.2b).
const SEE_THROUGH_FACE_TYPE: i32 = 0x38;
const FLAT_FACE_TYPE: i32 = 0x19;
const SHINY_FACE_TYPE: i32 = 0x29;
/// The crease beyond which faces do not share a smoothed normal (`SMOOTHING_CREASE_DEGREES`).
pub const SMOOTHING_CREASE_DEGREES: f64 = 60.0;

/// Feet per vertex unit at a magnify value (`binScale`).
pub fn bin_scale(magnify: Option<i32>) -> f64 {
    let m = match magnify {
        Some(m) if m != 0 => m as f64,
        _ => 65536.0,
    };
    65536.0 / (m * 128.0)
}

/// JavaScript's `Math.round`: halves go up.
pub(crate) fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

struct Group {
    mesh: ModelMesh,
    normals: Vec<f64>,
}

/// Decode a model (`decodeModel`): `None` for anything that is not a plain MRGL model; an animated BIN lists its
/// frame models in `frame_names` and has no meshes. `unit_scale` multiplies the model's size.
pub fn decode_model(bytes: &[u8], name: &str, unit_scale: f64) -> Option<Model> {
    decode_model_with_precision(bytes, name, unit_scale, false)
}

/// The default 3D cockpit exports use the low bit of the BIN coordinates for fine model detail.
/// Retain it only when loading this cab, not for legacy track/truck geometry or custom layouts.
pub(crate) fn decode_default_cockpit_model(bytes: &[u8], name: &str) -> Option<Model> {
    decode_model_with_precision(bytes, name, 1.0, name.eq_ignore_ascii_case("_DEFAULT_CP.BIN"))
}

fn vertex_coord(word: i32, scale: f64, full_precision: bool) -> f64 {
    if full_precision { word as f64 * (scale * 0.5) } else { (word >> 1) as f64 * scale }
}

fn decode_model_with_precision(bytes: &[u8], name: &str, unit_scale: f64, full_precision: bool) -> Option<Model> {
    let bin = parse_bin(bytes).ok()?;
    if bin.kind == BinKind::Animated {
        return Some(Model { name: name.into(), frame_names: bin.frame_names.clone(), frame_seconds: bin.frame_seconds, ..Default::default() });
    }
    if bin.kind != BinKind::Mrgl || !bin.vertex_list_valid {
        return None;
    }
    let magnify = bin.magnify_records.last().copied().or(bin.magnify);
    let scale = bin_scale(magnify) * unit_scale;
    let w = &bin.vertices;
    let count = w.len() / 3;
    let (mut vx, mut vy, mut vz) = (vec![0f32; count], vec![0f32; count], vec![0f32; count]);
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for i in 0..count {
        let g = [w[i * 3], w[i * 3 + 1], w[i * 3 + 2]].map(|word| vertex_coord(word, scale, full_precision));
        vx[i] = g[0] as f32;
        vy[i] = g[1] as f32;
        vz[i] = -g[2] as f32;
        for k in 0..3 {
            lo[k] = lo[k].min(g[k]);
            hi[k] = hi[k].max(g[k]);
        }
    }
    // Where each vertex is once the vehicle is driven flat (Community Patch 4 beta 0.56's MCRU, OpenPhotex docs/BIN.md).
    let crush = bin.crush.as_ref().filter(|c| c.vertices.len() == w.len()).map(|c| ModelCrushed {
        sink_ft: f64::from(c.sink) * scale * 0.5,
        places: (0..count)
            .map(|i| {
                let g = [c.vertices[i * 3], c.vertices[i * 3 + 1], c.vertices[i * 3 + 2]].map(|word| vertex_coord(word, scale, full_precision));
                ([vx[i], vy[i], vz[i]], [g[0] as f32, g[1] as f32, -g[2] as f32])
            })
            .collect(),
    });
    let mut groups: Vec<Group> = Vec::new();
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut texture_names: Vec<String> = Vec::new();
    for face in &bin.faces {
        let idx = &face.vertex_indices;
        if idx.len() < 3 {
            continue;
        }
        let texture_name = face.texture_name.to_uppercase();
        let flags = face.material.map(|m| bin.materials.get(m).map_or(0, |mat| mat.flags));
        let blended = flags.is_some_and(|f| f & mrglmat::BLEND != 0);
        let cutout = match flags {
            Some(f) => f & (mrglmat::ALPHATEST | mrglmat::TEXSOLID) != 0,
            None => CUTOUT_FACE_TYPES.contains(&face.opcode),
        };
        let flat = face.opcode == FLAT_FACE_TYPE || texture_name.is_empty();
        let frames: Option<Vec<String>> = match &face.texture_frames {
            Some(f) if !flat && f.len() > 1 => Some(f.iter().map(|n| n.to_uppercase()).collect()),
            _ => None,
        };
        // How long each frame lasts, the record's own (0 where it gives none).
        let frame_seconds = frames.as_ref().and(face.texture_frame_seconds).unwrap_or(0.0) as f32;
        let shiny = !flat && face.opcode == SHINY_FACE_TYPE;
        let see_through = !flat && face.opcode == SEE_THROUGH_FACE_TYPE;
        let sheet = see_through && face.stored_normal == [0; 3];
        let opacity = face.opacity.filter(|&o| see_through && o < 1.0).map(|o| o as f32);
        let key = format!(
            "{}|{}|{}|{}|{}|{frame_seconds}|{sheet}|{opacity:?}",
            if flat { format!("#{}", face.solid_color) } else if let Some(f) = &frames { f.join(",") } else { texture_name.clone() },
            if blended { "b" } else if cutout { "c" } else { "o" },
            face.material.map_or("-".into(), |m| m.to_string()),
            face.material2.map_or("-".into(), |m| m.to_string()),
            if shiny { "s" } else { "" }
        );
        let gi = match by_key.get(&key) {
            Some(&g) => g,
            None => {
                let material: Option<&BinMaterial> = face.material.and_then(|m| bin.materials.get(m));
                groups.push(Group {
                    mesh: ModelMesh {
                        texture_name: if flat { String::new() } else { texture_name.clone() },
                        texture_frames: frames.clone().unwrap_or_default(),
                        frame_seconds,
                        opacity,
                        color: if flat { Some(face.solid_color as u32) } else { None },
                        cutout,
                        blended,
                        // A Community Patch 3 material's TWOSIDED draws both faces (track-scene.js `modelMaterial`:
                        // `side: flags & F.TWOSIDED ? DoubleSide : FrontSide`); a legacy face is one-sided. The flags are
                        // part of the group's key (the material's index), so the group shares them.
                        double_sided: sheet || flags.is_some_and(|f| f & mrglmat::TWOSIDED != 0),
                        shiny,
                        emissive: material.as_ref().is_some_and(|m| m.flags & mrglmat::EMISSIVE != 0),
                        translucency: material.filter(|m| m.flags & mrglmat::LIT != 0).map_or(0.0, |m| (m.translucency as f32 / 65536.0).clamp(0.0, 1.0)),
                        // The record itself, for the renderer to map (worker/models.js `material`).
                        material: material.cloned(),
                        // MATERIAL2's normal strength (`normalStrength`).
                        normal_strength: face
                            .material2
                            .and_then(|m| bin.materials2.get(m))
                            .filter(|m| m.flags2 & openphotex::model::bin::mrglmat2::NORMALMAP != 0)
                            .map(|m| m.normal_strength as f32),
                        ..Default::default()
                    },
                    normals: Vec::new(),
                });
                if !flat {
                    for n in frames.clone().unwrap_or_else(|| vec![texture_name.clone()]) {
                        if !texture_names.contains(&n) {
                            texture_names.push(n);
                        }
                    }
                }
                by_key.insert(key, groups.len() - 1);
                groups.len() - 1
            }
        };
        let g = &mut groups[gi];
        for t in 1..idx.len() - 1 {
            let k = [0, t + 1, t];
            let tri = k.map(|j| idx[j]);
            if tri.iter().any(|&n| n < 0 || n as usize >= count) {
                continue;
            }
            let [a, b, c] = tri.map(|n| n as usize);
            let e1 = [vx[b] as f64 - vx[a] as f64, vy[b] as f64 - vy[a] as f64, vz[b] as f64 - vz[a] as f64];
            let e2 = [vx[c] as f64 - vx[a] as f64, vy[c] as f64 - vy[a] as f64, vz[c] as f64 - vz[a] as f64];
            let mut n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let len = if len == 0.0 { 1.0 } else { len };
            n = n.map(|v| v / len);
            for j in 0..3 {
                let v = tri[j] as usize;
                g.mesh.positions.extend([vx[v], vy[v], vz[v]]);
                g.normals.extend(n);
                g.mesh.uvs.push((face.u.get(k[j]).copied().unwrap_or(0) as f64 / BIN_UV_SCALE) as f32);
                g.mesh.uvs.push((face.v.get(k[j]).copied().unwrap_or(0) as f64 / BIN_UV_SCALE) as f32);
            }
        }
    }
    {
        let mut parts: Vec<(&[f32], &mut Vec<f64>)> = groups.iter_mut().map(|g| (g.mesh.positions.as_slice(), &mut g.normals)).collect();
        smooth_normals(&mut parts, SMOOTHING_CREASE_DEGREES);
    }
    let meshes = groups
        .into_iter()
        .filter(|g| !g.mesh.positions.is_empty())
        .map(|g| ModelMesh { normals: g.normals.iter().map(|&v| v as f32).collect(), ..g.mesh })
        .collect();
    Some(Model {
        name: name.into(),
        meshes,
        texture_names,
        bounds: if count > 0 { Some(Bounds { min: lo, max: hi }) } else { None },
        physics: bin.physics,
        crush,
        ..Default::default()
    })
}

/// Smooth each corner's normal over the faces that meet at its position (`smoothNormals`): area weighted, faces
/// bent past `crease_degrees` from the corner's own left out. Each part is unindexed triangles and its normals,
/// rewritten in place; a degenerate face keeps its normals.
pub fn smooth_normals(parts: &mut [(&[f32], &mut Vec<f64>)], crease_degrees: f64) {
    let cos_crease = (crease_degrees * std::f64::consts::PI / 180.0).cos();
    let key = |p: &[f32], i: usize| -> (i64, i64, i64) {
        (js_round(p[i] as f64 * 1000.0) as i64, js_round(p[i + 1] as f64 * 1000.0) as i64, js_round(p[i + 2] as f64 * 1000.0) as i64)
    };
    // Each face's unnormalised normal [x, y, z, length], and the faces at each position.
    let mut at: HashMap<(i64, i64, i64), Vec<[f64; 4]>> = HashMap::new();
    let faces: Vec<Vec<[f64; 4]>> = parts
        .iter()
        .map(|(p, _)| {
            let mut out = Vec::with_capacity(p.len() / 9);
            let mut i = 0;
            while i + 8 < p.len() {
                let f = |k: usize| p[i + k] as f64;
                let (abx, aby, abz) = (f(3) - f(0), f(4) - f(1), f(5) - f(2));
                let (acx, acy, acz) = (f(6) - f(0), f(7) - f(1), f(8) - f(2));
                let (x, y, z) = (aby * acz - abz * acy, abz * acx - abx * acz, abx * acy - aby * acx);
                let n = [x, y, z, (x * x + y * y + z * z).sqrt()];
                for c in 0..3 {
                    at.entry(key(p, i + c * 3)).or_default().push(n);
                }
                out.push(n);
                i += 9;
            }
            out
        })
        .collect();
    for (part, own_faces) in parts.iter_mut().zip(&faces) {
        let (p, normals) = part;
        for (face, own) in own_faces.iter().enumerate() {
            if own[3] == 0.0 {
                continue;
            }
            for c in 0..3 {
                let o = face * 9 + c * 3;
                let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
                for other in &at[&key(p, o)] {
                    if other[3] == 0.0 {
                        continue;
                    }
                    let cos = (own[0] * other[0] + own[1] * other[1] + own[2] * other[2]) / (own[3] * other[3]);
                    if cos >= cos_crease {
                        x += other[0];
                        y += other[1];
                        z += other[2];
                    }
                }
                let len = (x * x + y * y + z * z).sqrt();
                if len > 0.0 {
                    normals[o] = x / len;
                    normals[o + 1] = y / len;
                    normals[o + 2] = z / len;
                }
            }
        }
    }
}

/// An animated BIN resolved to its first frame that has meshes, the frames as morph targets when they agree
/// (`resolveKeyframeModel`). `frame` decodes a frame model by name. A model with no frame names is returned as is.
pub fn resolve_keyframe_model(model: Option<Model>, frame: impl Fn(&str) -> Option<Model>) -> Option<Model> {
    let model = model?;
    if model.frame_names.is_empty() {
        return Some(model);
    }
    let frames: Vec<Option<Model>> = model.frame_names.iter().map(|n| frame(n)).collect();
    let Some(first) = frames.iter().flatten().find(|f| !f.meshes.is_empty()) else { return Some(model) };
    let mut drawable = first.clone();
    drawable.name = model.name.clone();
    drawable.frame_names = model.frame_names.clone();
    drawable.frame_seconds = model.frame_seconds;
    let usable: Vec<&Model> = frames.iter().flatten().filter(|f| !f.meshes.is_empty()).collect();
    if let Some(k) = keyframe_morphs(first, &usable) {
        drawable.keyframes = k;
    }
    Some(drawable)
}

/// The frames' positions and normals as morph targets, frame 0 included, or `None` when they do not agree with
/// `base` mesh for mesh (`keyframeMorphs`).
pub fn keyframe_morphs(base: &Model, frames: &[&Model]) -> Option<Vec<Keyframe>> {
    if frames.len() < 2 {
        return None;
    }
    let mut out = Vec::new();
    for f in frames {
        if f.meshes.len() != base.meshes.len() {
            return None;
        }
        let mut meshes = Vec::new();
        for (s, b) in f.meshes.iter().zip(&base.meshes) {
            if s.positions.len() != b.positions.len() || s.normals.len() != b.normals.len() {
                return None;
            }
            meshes.push((s.positions.clone(), s.normals.clone()));
        }
        out.push(Keyframe { meshes });
    }
    Some(out)
}

/// A model's triangles in the game frame for Community Patch 4's triangle collision (`collisionSoupOfModel`):
/// nine numbers a triangle, each triangle's texture (an index into `textures`, -1 for none).
pub struct CollisionSoup {
    pub positions: Vec<f32>,
    pub texture_index: Vec<i16>,
    pub textures: Vec<String>,
}

pub fn collision_soup_of_model(model: Option<&Model>) -> Option<CollisionSoup> {
    let meshes = &model?.meshes;
    let count: usize = meshes.iter().map(|m| m.positions.len() / 9).sum();
    if count == 0 {
        return None;
    }
    let mut positions = Vec::with_capacity(count * 9);
    let mut texture_index = Vec::with_capacity(count);
    let mut textures: Vec<String> = Vec::new();
    for m in meshes {
        let ti = if m.texture_name.is_empty() {
            -1
        } else {
            match textures.iter().position(|t| t == &m.texture_name) {
                Some(i) => i as i16,
                None => {
                    textures.push(m.texture_name.clone());
                    (textures.len() - 1) as i16
                }
            }
        };
        for tri in m.positions.as_chunks::<9>().0 {
            for c in 0..3 {
                positions.extend([tri[c * 3], tri[c * 3 + 1], -tri[c * 3 + 2]]);
            }
            texture_index.push(ti);
        }
    }
    Some(CollisionSoup { positions, texture_index, textures })
}

/// The frames Community Patch 4 takes from an ANIMATED_BIN record (type 0x20): the first 16 (OpenMTM2
/// CP4_EXE_ANALYSIS.md 20.2; `KEYFRAMED_COLLISION_FRAMES`).
pub const KEYFRAMED_COLLISION_FRAMES: usize = 16;

/// An animated model's key frames as collision soups (`keyframedCollisionSoup`): each frame's triangles in the order
/// and frame of `collision_soup_of_model`, and the time one frame lasts as CP4's 16.16 clock counts it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyframedSoup {
    pub frames: Vec<Vec<f32>>,
    pub frame_ticks: f64,
}

/// Community Patch 4 beta 0.54 hotfix 2's keyframed shapes (OpenMTM2 `src/worker/models.js`
/// `keyframedCollisionSoup`, CP4_EXE_ANALYSIS.md 20): the first 16 frames. None for a model that is not animated, has a
/// frame missing or unlike the first (`resolve_keyframe_model` drops those), or no frame time; CP4 then keeps its
/// static shape.
pub fn keyframed_collision_soup(model: Option<&Model>) -> Option<KeyframedSoup> {
    let model = model?;
    let frames = &model.keyframes;
    let seconds = model.frame_seconds.unwrap_or(f64::NAN);
    if frames.is_empty() || !(seconds > 0.0) || frames.len() != model.frame_names.len() {
        return None;
    }
    let frame_ticks = js_round(seconds * 65536.0);
    let used = &frames[..frames.len().min(KEYFRAMED_COLLISION_FRAMES)];
    if !(frame_ticks > 0.0) || used.len() as f64 * frame_ticks >= 2147483648.0 {
        return None;
    }
    let mut soups: Vec<Vec<f32>> = Vec::with_capacity(used.len());
    for frame in used {
        let meshes = model
            .meshes
            .iter()
            .zip(&frame.meshes)
            .map(|(m, (positions, _))| ModelMesh { positions: positions.clone(), ..m.clone() })
            .collect();
        let posed = Model { meshes, ..Model::default() };
        let soup = collision_soup_of_model(Some(&posed))?;
        if soups.first().is_some_and(|first| soup.positions.len() != first.len()) {
            return None;
        }
        soups.push(soup.positions);
    }
    Some(KeyframedSoup { frames: soups, frame_ticks })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A closed 40 x 4 x 40 ft slab's triangles, centred on `y` (scene frame: the soups mirror z back).
    fn slab(y: f32) -> Vec<f32> {
        let c = |x: f32, yy: f32, z: f32| [x * 20.0, yy * 2.0 + y, z * 20.0];
        let quads = [
            [c(-1.0, 1.0, -1.0), c(-1.0, 1.0, 1.0), c(1.0, 1.0, 1.0), c(1.0, 1.0, -1.0)],
            [c(-1.0, -1.0, -1.0), c(1.0, -1.0, -1.0), c(1.0, -1.0, 1.0), c(-1.0, -1.0, 1.0)],
            [c(-1.0, -1.0, -1.0), c(-1.0, 1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, -1.0, -1.0)],
            [c(-1.0, -1.0, 1.0), c(1.0, -1.0, 1.0), c(1.0, 1.0, 1.0), c(-1.0, 1.0, 1.0)],
            [c(-1.0, -1.0, -1.0), c(-1.0, -1.0, 1.0), c(-1.0, 1.0, 1.0), c(-1.0, 1.0, -1.0)],
            [c(1.0, -1.0, -1.0), c(1.0, 1.0, -1.0), c(1.0, 1.0, 1.0), c(1.0, -1.0, 1.0)],
        ];
        quads.iter().flat_map(|[a, b, d, e]| [*a, *b, *d, *a, *d, *e]).flatten().collect()
    }

    /// A resolved animated model: frame 0's meshes, every frame's positions, the control file's frame time.
/// A vehicle's crushed places are read beside its own, in the scene's frame (OpenMTM2 tests/model-crush.test.mjs).
    #[test]
    fn a_models_crushed_places() {
        let vertices = [0, 0, 0, 512, 0, 0, 0, 1024, 256];
        let mut words = vec![20, 65536, 2, 0, 3];
        words.extend(vertices);
        words.extend([0x19, 3, 0, 0, 65536, 0, 0, 1, 2, 0]);
        let whole = words.clone();
        words.extend([1, 0, 300, 0, 0, 0, 0, 3, 0, 200, 0, 0, 512, 0, 0, 0, 0, 300, 256, 0, 92, 0x5552_434d, 0]);
        let bytes = |w: &[i32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let crush = decode_model(&bytes(&words), "CAR.BIN", 1.0).unwrap().crush.unwrap();
        assert_eq!(crush.sink_ft, 300.0 / 256.0);
        assert_eq!(crush.places[2], ([0.0, 4.0, -1.0], [0.0, 300.0 / 256.0, -1.0]));
        assert_eq!(decode_model(&bytes(&whole), "CAR.BIN", 1.0).unwrap().crush, None);
    }

        fn animated(frame_ys: &[f32], frame_seconds: Option<f64>) -> Model {
        let keyframes: Vec<Keyframe> = frame_ys
            .iter()
            .map(|&y| Keyframe { meshes: vec![(slab(y), vec![0.0; slab(y).len()])] })
            .collect();
        Model {
            name: "REX.BIN".into(),
            meshes: vec![ModelMesh { texture_name: "REX.RAW".into(), positions: slab(frame_ys[0]), ..ModelMesh::default() }],
            frame_names: (0..frame_ys.len()).map(|i| format!("REX{i}.BIN")).collect(),
            frame_seconds,
            keyframes,
            ..Model::default()
        }
    }

    // OpenMTM2 tests/cp4-keyframed.test.mjs, "an animated model's key frames as collision soups".
    #[test]
    fn an_animated_models_key_frames_as_collision_soups() {
        let kf = keyframed_collision_soup(Some(&animated(&[0.0, 4.0], Some(0.5)))).expect("soups");
        assert_eq!(kf.frame_ticks, 32768.0);
        assert_eq!(kf.frames.len(), 2);
        assert_eq!(kf.frames[0].len(), 12 * 9);
        // The second frame 4 ft higher; z back in the game frame.
        assert_eq!(kf.frames[1][1] - kf.frames[0][1], 4.0);
        assert_eq!(kf.frames[0][2], -slab(0.0)[2]);
        // CP4 takes the first 16 frames of a record.
        let many: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let kf = keyframed_collision_soup(Some(&animated(&many, Some(0.5)))).expect("soups");
        assert_eq!(kf.frames.len(), KEYFRAMED_COLLISION_FRAMES);
        // No frame time, a frame missing, a still model: none.
        assert!(keyframed_collision_soup(Some(&animated(&[0.0, 4.0], None))).is_none());
        let missing = Model { frame_names: vec!["A".into(), "B".into(), "C".into()], ..animated(&[0.0, 4.0], Some(0.5)) };
        assert!(keyframed_collision_soup(Some(&missing)).is_none());
        let still = Model { name: "BOX".into(), meshes: vec![ModelMesh { positions: slab(0.0), ..ModelMesh::default() }], ..Model::default() };
        assert!(keyframed_collision_soup(Some(&still)).is_none());
    }

    #[test]
    fn default_cockpit_preserves_substep_vertices() {
        let scale = bin_scale(Some(65535));
        assert_eq!(vertex_coord(754, scale, false), vertex_coord(755, scale, false));
        assert!(vertex_coord(753, scale, true) < vertex_coord(754, scale, true));
        assert!(vertex_coord(754, scale, true) < vertex_coord(755, scale, true));
        assert_eq!(vertex_coord(-755, scale, true), -vertex_coord(755, scale, true));
    }

    // OpenMTM2 tests/models.test.mjs, "a rotor's square".
    #[test]
    fn a_rotors_square_keeps_its_cycles_time_its_opacity_and_both_sides() {
        let mut bytes: Vec<u8> = Vec::new();
        let ints = |out: &mut Vec<u8>, v: &[i32]| v.iter().for_each(|w| out.extend(w.to_le_bytes()));
        ints(&mut bytes, &[0x14, 65536, 2, 0, 4, 0, 0, 0, 2560, 0, 0, 2560, 0, 2560, 0, 0, 2560, 0x1d, 0, 2, 0, 0x400, 0, 0]);
        for name in ["rotor1.raw", "rotor2.raw"] {
            let mut field = [0u8; 32];
            field[..name.len()].copy_from_slice(name.as_bytes());
            bytes.extend(field);
        }
        ints(&mut bytes, &[0x3d, 0x4000]);
        // One with a stored normal is culled by it, as the engine does.
        for ny in [0, 65536] {
            ints(&mut bytes, &[0x38, 4, 0, ny, 0, 0, 0, 0, 0, 1, 0xff0000, 0, 2, 0xff0000, 0xff0000, 3, 0, 0xff0000]);
        }
        ints(&mut bytes, &[0]);
        let model = decode_model(&bytes, "HELI.BIN", 1.0).expect("a model");
        assert_eq!(model.meshes.iter().map(|m| m.double_sided).collect::<Vec<_>>(), [true, false]);
        let m = &model.meshes[0];
        assert_eq!(m.texture_frames, ["ROTOR1.RAW", "ROTOR2.RAW"]);
        assert_eq!((m.frame_seconds, m.opacity, m.cutout, m.blended), (1.0 / 64.0, Some(64.0 / 255.0), true, false));
    }

    #[test]
    fn scale_and_round_follow_the_js() {
        assert_eq!(bin_scale(None), 1.0 / 128.0);
        assert_eq!(bin_scale(Some(0)), 1.0 / 128.0);
        assert_eq!(bin_scale(Some(32768)), 2.0 / 128.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(2.5), 3.0);
    }

    #[test]
    fn two_faces_at_a_shallow_angle_share_their_normal() {
        // Two triangles meeting along an edge, folded 20 degrees.
        let a: Vec<f32> = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let b: Vec<f32> = vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -0.364, -1.0];
        let (mut na, mut nb) = (vec![0.0; 9], vec![0.0; 9]);
        smooth_normals(&mut [(&a, &mut na), (&b, &mut nb)], 60.0);
        // The shared corner (0, 0, 0) takes a normal between the two faces'.
        assert!((na[1] - nb[4]).abs() < 1e-12);
    }
}
