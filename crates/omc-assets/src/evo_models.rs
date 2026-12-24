//! 4x4 Evolution models and art in the shapes the renderer draws. Ports OpenMTM2 `src/worker/evo-models.js`
//! (`decodeSmfModel`, `loadEvoTexture`, `loadEvoModelTextures`, `planeFits`, `hasBackToBackFaces`). Pure apart from
//! the archive reads.
//!
//! A `.SMF` is read by OpenPhotex in the game's axes; as for MTM2's models the scene mirrors z, so a vertex becomes
//! (x, y, -z) and every triangle is emitted reversed. The file's own normals are kept (a missing one takes its face's).
//! Frame 0 is the mesh; a model whose groups have more frames carries them as keyframes. Reduced-detail and hidden
//! groups are left out unless nothing would be left. A texture is an indexed `.RAW` with its same-stem `.ACT` and an
//! optional `.OPA` opacity plane, or Evo 2's `.TIF`; art with an opacity plane is drawn as a cutout, but a group that
//! calls itself OPAQUE under a plane that was not made for it (`planeFits`).

use crate::model::js_round;
use crate::pod_set::PodSet;
use crate::render_data::{ArtSource, Bounds, Keyframe, Model, ModelMesh, Texture};
use openphotex::evo::smf::{parse_smf, smf_texture_reference, SmfFrame, SmfGroup};
use openphotex::pod::pod_path_title;
use openphotex::texture::act::decode_act_palette;
use openphotex::texture::raw::{apply_opacity_plane, decode_raw_texture, raw_texture_side, DecodeRawTextureOptions, RawTextureFamily};
use openphotex::texture::tiff::{decode_tiff, is_tiff};
use std::collections::{HashMap, HashSet};

/// What an SMF group's material says beyond the drawn mesh, one per mesh of the model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmfMeshInfo {
    /// The material's own transparent flag.
    pub transparent: bool,
    /// Evo 2's `v1` form: its bump texture.
    pub bump_texture_name: Option<String>,
}

pub(crate) fn stem_upper(name: &str) -> String {
    let t = pod_path_title(name);
    match t.rfind('.') {
        Some(i) => t[..i].to_string(),
        None => t,
    }
}

/// The unit normal of the triangle whose first corner is vertex `i` of `positions`, by its winding (`faceNormal`).
fn face_normal(p: &[f32], i: usize) -> [f64; 3] {
    let o = i * 3;
    let g = |k: usize| p[o + k] as f64;
    let (ux, uy, uz) = (g(3) - g(0), g(4) - g(1), g(5) - g(2));
    let (vx, vy, vz) = (g(6) - g(0), g(7) - g(1), g(8) - g(2));
    let (nx, ny, nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
    let l = (nx * nx + ny * ny + nz * nz).sqrt();
    if l != 0.0 { [nx / l, ny / l, nz / l] } else { [0.0, 1.0, 0.0] }
}

/// Whether a mesh has two faces back to back in one plane (`hasBackToBackFaces`).
pub fn has_back_to_back_faces(positions: &[f32]) -> bool {
    let mut planes = HashSet::new();
    let key = |n: [f64; 3], d: f64| (js_round(n[0] * 50.0) as i64, js_round(n[1] * 50.0) as i64, js_round(n[2] * 50.0) as i64, js_round(d * 10.0) as i64);
    let mut i = 0;
    while i + 2 < positions.len() / 3 {
        let n = face_normal(positions, i);
        let d = n[0] * positions[i * 3] as f64 + n[1] * positions[i * 3 + 1] as f64 + n[2] * positions[i * 3 + 2] as f64;
        if planes.contains(&key(n.map(|v| -v), -d)) {
            return true;
        }
        planes.insert(key(n, d));
        i += 3;
    }
    false
}

/// A group's triangles at a frame: positions and normals, z mirrored, winding reversed.
fn emit(group: &SmfGroup, frame: &SmfFrame, bounds: Option<(&mut [f64; 3], &mut [f64; 3])>) -> (Vec<f32>, Vec<f32>) {
    let (p, n) = (&frame.positions, &frame.normals);
    let count = group.indices.len() - group.indices.len() % 3;
    let mut positions = vec![0f32; count * 3];
    let mut normals = vec![0f32; count * 3];
    let mut bounds = bounds;
    let mut i = 0;
    while i < count {
        let corners = [group.indices[i], group.indices[i + 2], group.indices[i + 1]];
        for (k, &v) in corners.iter().enumerate() {
            let (v, o) = (v as usize, (i + k) * 3);
            let at = |a: &Vec<f64>, k: usize| a.get(v * 3 + k).copied();
            positions[o] = at(p, 0).unwrap_or(f64::NAN) as f32;
            positions[o + 1] = at(p, 1).unwrap_or(f64::NAN) as f32;
            positions[o + 2] = -at(p, 2).unwrap_or(f64::NAN) as f32;
            normals[o] = at(n, 0).unwrap_or(0.0) as f32;
            normals[o + 1] = at(n, 1).unwrap_or(1.0) as f32;
            normals[o + 2] = -at(n, 2).unwrap_or(0.0) as f32;
            if let Some((lo, hi)) = bounds.as_mut() {
                for a in 0..3 {
                    let value = at(p, a).unwrap_or(f64::NAN);
                    if value < lo[a] {
                        lo[a] = value;
                    }
                    if value > hi[a] {
                        hi[a] = value;
                    }
                }
            }
        }
        i += 3;
    }
    let mut i = 0;
    while i < count {
        let face = face_normal(&positions, i);
        for k in 0..3 {
            let o = (i + k) * 3;
            let (a, b, c) = (normals[o] as f64, normals[o + 1] as f64, normals[o + 2] as f64);
            if (a * a + b * b + c * c).sqrt() < 1e-3 {
                normals[o] = face[0] as f32;
                normals[o + 1] = face[1] as f32;
                normals[o + 2] = face[2] as f32;
            }
        }
        i += 3;
    }
    (positions, normals)
}

/// Decode a model (`decodeSmfModel`): the model and, mesh by mesh, its material's flags. `None` when OpenPhotex
/// refuses the file (the JS throws, and its callers take that as no model).
pub fn decode_smf_model(bytes: &[u8], name: &str) -> Option<(Model, Vec<SmfMeshInfo>)> {
    decode_smf_model_kept(bytes, name, &|_| true)
}

/// `decodeSmfModel` with its `keep`: groups left out by name (a truck's parts that are not fitted), unless that would
/// leave nothing.
pub fn decode_smf_model_kept(bytes: &[u8], name: &str, keep: &dyn Fn(&str) -> bool) -> Option<(Model, Vec<SmfMeshInfo>)> {
    let smf = parse_smf(bytes, name).ok()?;
    let usable: Vec<&SmfGroup> = smf.groups.iter().filter(|g| g.indices.len() >= 3 && !g.frames.is_empty()).collect();
    let preferred: Vec<&SmfGroup> = usable.iter().copied().filter(|g| g.visible && !g.lod_group).collect();
    let listed = if preferred.is_empty() { usable } else { preferred };
    let kept: Vec<&SmfGroup> = listed.iter().copied().filter(|g| keep(&g.name)).collect();
    let groups = if kept.is_empty() { listed } else { kept };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut texture_names: Vec<String> = Vec::new();
    let mut meshes = Vec::new();
    let mut info = Vec::new();
    for group in &groups {
        let (positions, normals) = emit(group, &group.frames[0], Some((&mut lo, &mut hi)));
        let t = &group.frames[0].uvs;
        let count = positions.len() / 3;
        let mut uvs = vec![0f32; count * 2];
        let mut i = 0;
        while i < count {
            for (k, &v) in [group.indices[i], group.indices[i + 2], group.indices[i + 1]].iter().enumerate() {
                let v = v as usize;
                uvs[(i + k) * 2] = t.get(v * 2).copied().unwrap_or(0.0) as f32;
                uvs[(i + k) * 2 + 1] = t.get(v * 2 + 1).copied().unwrap_or(0.0) as f32;
            }
            i += 3;
        }
        let texture_name = smf_texture_reference(Some(&group.material.texture_name)).unwrap_or_default();
        if !texture_name.is_empty() && !texture_names.contains(&texture_name) {
            texture_names.push(texture_name.clone());
        }
        let transparent = group.material.transparent;
        info.push(SmfMeshInfo { transparent, bump_texture_name: smf_texture_reference(group.material.bump_texture_name.as_deref()) });
        meshes.push(ModelMesh {
            group_name: group.name.clone(),
            color: if texture_name.is_empty() { Some(0x808080) } else { None },
            texture_name,
            cutout: transparent,
            double_sided: transparent || !has_back_to_back_faces(&positions),
            positions,
            normals,
            uvs,
            ..Default::default()
        });
    }
    let frame_count = groups.iter().map(|g| g.frames.len()).max().unwrap_or(1).max(1);
    let keyframes = if frame_count > 1 {
        (0..frame_count)
            .map(|f| Keyframe {
                meshes: groups
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        if g.frames.len() > 1 {
                            emit(g, &g.frames[f % g.frames.len()], None)
                        } else {
                            (meshes[i].positions.clone(), meshes[i].normals.clone())
                        }
                    })
                    .collect(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let bounds = (!meshes.is_empty()).then_some(Bounds { min: lo, max: hi });
    Some((Model { name: name.into(), meshes, texture_names, bounds, keyframes, ..Default::default() }, info))
}

/// A texture a model or a level names (`loadEvoTexture`), or `None`.
pub fn load_evo_texture(vfs: &PodSet, name: &str) -> Option<Texture> {
    let title = pod_path_title(name);
    let stem = stem_upper(&title);
    if stem.is_empty() {
        return None;
    }
    let bytes = [title.clone(), format!("{stem}.RAW"), format!("{stem}.TIF")]
        .iter()
        .find_map(|c| vfs.read(&format!("ART\\{c}")).ok().flatten())?;
    let opa = vfs.read(&format!("ART\\{stem}.OPA")).ok().flatten();
    let (mut image, source) = if is_tiff(Some(&bytes)) {
        (decode_tiff(&bytes, &title).ok()?.image, ArtSource::Tif)
    } else {
        let act = vfs.read(&format!("ART\\{stem}.ACT")).ok().flatten()?;
        let palette = decode_act_palette(&act)?;
        if raw_texture_side(bytes.len(), RawTextureFamily::Evo) == 0 {
            return None;
        }
        let mut img = decode_raw_texture(&bytes, &palette, DecodeRawTextureOptions { family: RawTextureFamily::Evo, cutout: false }).ok()?;
        img.has_alpha = false;
        (img, ArtSource::Raw)
    };
    apply_opacity_plane(&mut image, opa.as_deref());
    Some(Texture { name: title, width: image.width as u32, height: image.height as u32, rgba: image.rgba, source, has_alpha: image.has_alpha })
}

/// Whether the opacity keeps the art under the middles of at least a quarter of the mesh's triangles (`planeFits`).
fn plane_fits(mesh: &ModelMesh, t: &Texture) -> bool {
    let uv = &mesh.uvs;
    let triangles = uv.len() / 6;
    if triangles == 0 {
        return true;
    }
    let (w, h) = (t.width as i64, t.height as i64);
    let mut kept = 0;
    for k in 0..triangles {
        let u = (uv[k * 6] as f64 + uv[k * 6 + 2] as f64 + uv[k * 6 + 4] as f64) / 3.0;
        let v = (uv[k * 6 + 1] as f64 + uv[k * 6 + 3] as f64 + uv[k * 6 + 5] as f64) / 3.0;
        let x = (((u - u.floor()) * w as f64).floor() as i64).clamp(0, w - 1);
        let y = (((v - v.floor()) * h as f64).floor() as i64).clamp(0, h - 1);
        if t.rgba[((y * w + x) * 4 + 3) as usize] >= 128 {
            kept += 1;
        }
    }
    kept * 4 >= triangles
}

/// Every texture the models name, decoded once (`loadEvoModelTextures`); the meshes' cutout and two-sided flags are
/// settled from the art. Names not found go in `missing` (as `ART\<name>`).
pub fn load_evo_model_textures<'a>(vfs: &PodSet, models: impl Iterator<Item = &'a mut Model>, missing: &mut HashSet<String>) -> HashMap<String, Texture> {
    let models: Vec<&mut Model> = models.collect();
    let mut names: Vec<String> = Vec::new();
    for m in &models {
        for mesh in &m.meshes {
            if !mesh.texture_name.is_empty() && !names.contains(&mesh.texture_name) {
                names.push(mesh.texture_name.clone());
            }
        }
    }
    use rayon::prelude::*;
    let loaded: Vec<Option<Texture>> = names.par_iter().map(|n| load_evo_texture(vfs, n)).collect();
    let mut textures = HashMap::new();
    for (n, t) in names.into_iter().zip(loaded) {
        match t {
            Some(t) => {
                textures.insert(n, t);
            }
            None => {
                missing.insert(format!("ART\\{n}"));
            }
        }
    }
    for m in models {
        for mesh in &mut m.meshes {
            if let Some(t) = textures.get(&mesh.texture_name).filter(|t| t.has_alpha) {
                mesh.cutout = mesh.cutout || !mesh.group_name.to_uppercase().starts_with("OPAQUE") || plane_fits(mesh, t);
            }
            if mesh.cutout {
                mesh.double_sided = true;
            }
        }
    }
    textures
}
