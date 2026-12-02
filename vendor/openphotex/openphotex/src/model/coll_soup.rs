//! Ports `src/model/coll-soup.ts`: a .BIN model as a collision triangle soup.
//!
//! Every facet fanned (v0, vi, vi+1), in feet, in the game frame (x right, y up, z forward) about the model's own
//! origin. This is how Community Patch 4 builds the triangles its collision solver tests (OpenMTM2
//! docs/CP4_EXE_ANALYSIS.md 11.2; CP4's author published no source code, this is our reading of the binary).
//!
//! CP4 walks the facet records itself: index lists 5, 6, 7, 8, 15, 21, 25, 26, 27, 33 and index plus UV 14, 17, 24,
//! 30, 34, 41, 51, 52, 56, 64. `parse_bin` returns faces for twelve of these; the other eight it strides over, and
//! they occur in none of the stock and community models, so on real data the soups agree.
//!
//! Units follow the model loaders: (word >> 1) * 65536 / (magnify * 128) feet, the last MRGL_MAGNIFY winning. CP4
//! refuses a model with no magnify; so does this (`None`).

use super::bin::{parse_bin, BinKind, BinModel};

/// `CollSoup`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollSoup {
    /// Nine numbers per triangle: three corners, feet, game frame.
    pub positions: Vec<f32>,
    /// The texture name of each triangle's face (upper case), as an index into `textures`; -1 for none.
    pub texture_index: Vec<i16>,
    pub textures: Vec<String>,
    /// Faces with fewer than three corners or an index past the vertex list.
    pub skipped: u32,
}

/// The soup of a parsed model, or `None` when it has no geometry or no magnify. `binCollisionSoup`.
pub fn bin_collision_soup(model: &BinModel) -> Option<CollSoup> {
    if model.kind != BinKind::Mrgl || !model.vertex_list_valid {
        return None;
    }
    let magnify = model.magnify_records.last().copied().or(model.magnify).filter(|&m| m != 0)?;
    let scale = 65536.0 / (magnify as f64 * 128.0);
    let w = &model.vertices;
    let count = (w.len() / 3) as i64;
    let mut soup = CollSoup { positions: Vec::new(), texture_index: Vec::new(), textures: Vec::new(), skipped: 0 };
    for face in &model.faces {
        let idx = &face.vertex_indices;
        if idx.len() < 3 || idx.iter().any(|&n| n < 0 || n as i64 >= count) {
            soup.skipped += 1;
            continue;
        }
        let name = face.texture_name.to_uppercase();
        let mut ti: i32 = -1;
        if !name.is_empty() {
            ti = match soup.textures.iter().position(|t| *t == name) {
                Some(i) => i as i32,
                None => {
                    soup.textures.push(name);
                    soup.textures.len() as i32 - 1
                }
            };
        }
        for k in 1..idx.len() - 1 {
            for n in [idx[0], idx[k], idx[k + 1]] {
                let at = n as usize * 3;
                for c in 0..3 {
                    soup.positions.push(((w[at + c] >> 1) as f64 * scale) as f32);
                }
            }
            // An Int16Array store.
            soup.texture_index.push(ti as i16);
        }
    }
    Some(soup)
}

/// The soup of a .BIN's bytes. `binBytesCollisionSoup`; fails as `parse_bin` does.
pub fn bin_bytes_collision_soup(bytes: &[u8]) -> Result<Option<CollSoup>, String> {
    Ok(bin_collision_soup(&parse_bin(bytes)?))
}
