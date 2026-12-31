//! Community Patch 4 beta 0.56's default cockpits (cockpit_hipol.pod, cockpit_lopol.pod and the like), made ready to
//! draw, ported from OpenMTM2 `src/worker/cockpit-atlas.js`. The exporter bakes the whole cab into a few pictures
//! (`_DEFAULT0` to `_DEFAULT5`, the wheel's `_DEFAULTW`, the shifter's `_DEFAULTS`), so what the earlier cockpit had as
//! parts of its own is told here by where it is on the model:
//!
//! - The shine mask. A normal map's alpha takes the shine away (OpenMTM2 docs/CP3_EXE_ANALYSIS.md 6: opaque is flat);
//!   these files have it the other way round, chrome 255 and rubber 0, so the padding would shine and the metal would
//!   not. The wheel's grip tells which way a file has it; where it is reversed the maps are turned over.
//! - The six small needles are part of the cab's picture: a mesh of their own (`AUXILIARY_NEEDLE`), to be lit with the
//!   headlights. Where they are is from PR #48 by och-dx.
//! - The gear letters. The print on the shifter's plate is a few texels a letter, at another place in every export. Each
//!   lamp model stands on its letter and has a clear picture of it (`_DEFAULTL`): that is drawn, in the gear's own
//!   colour (`LAMP_PICTURE`), instead of a plain disc.
//!
//! The files are never changed.

use crate::art::art_stem;
use crate::render_data::{ArtSource, Model, ModelMesh, Texture};
use omc_rules::cockpit3d::Layout;

const CAB: &str = "_DEFAULT_CP.BIN";
const WHEEL: &str = "_DEFAULT_CPW.BIN";
const LAMPS: [&str; 6] = ["_DEFAULT_CPLP.BIN", "_DEFAULT_CPLR.BIN", "_DEFAULT_CPLN.BIN", "_DEFAULT_CPL1.BIN", "_DEFAULT_CPL2.BIN", "_DEFAULT_CPL3.BIN"];
/// The pictures the cab, its wheel and its shifter are baked into.
pub const ATLAS_STEMS: [&str; 8] = ["_DEFAULT0", "_DEFAULT1", "_DEFAULT2", "_DEFAULT3", "_DEFAULT4", "_DEFAULT5", "_DEFAULTW", "_DEFAULTS"];
/// The picture with the instruments' side of the cab.
const DASH_STEM: &str = "_DEFAULT1";
/// The `group_name` of the mesh the small needles are put in.
pub const AUXILIARY_NEEDLE: &str = "AUXILIARY_NEEDLE";
/// The name the lamps' picture without its own colour goes by.
pub const LAMP_PICTURE: &str = "GEARLAMP";
/// The wheel's rim, feet from its axis: the grip and nothing else but a few clips.
const RIM_FT: f32 = 1.64;
/// Each small needle's axis in the cab, feet in the scene's frame (PR #48).
const NEEDLE_HUBS: [[f32; 3]; 6] = [[3.274, 1.813, -4.825], [3.884, 1.852, -4.578], [4.07, 1.563, -4.085], [3.508, 0.812, -4.632], [3.946, 0.887, -4.283], [3.498, 0.273, -4.235]];

/// Whether the models are a default cockpit baked into atlases.
pub fn is_atlas_cockpit(models: &[(String, Model)]) -> bool {
    models.iter().any(|(n, m)| n == CAB && m.meshes.iter().any(|x| art_stem(&x.texture_name) == DASH_STEM))
}

/// Whether the grip's normal map has an alpha that says "shiny" to the engine: the file's mask is the other way round.
fn shine_reversed(wheel: &Model, textures: &[Texture]) -> bool {
    let Some(map) = textures.iter().find(|t| t.name == "_DEFAULTW_N") else { return false };
    let (mut grip, mut clear) = (0, 0);
    for mesh in wheel.meshes.iter().filter(|m| art_stem(&m.texture_name) == "_DEFAULTW") {
        for (p, uv) in mesh.positions.as_chunks::<9>().0.iter().zip(mesh.uvs.as_chunks::<6>().0) {
            if !p.as_chunks::<3>().0.iter().all(|c| c[0].hypot(c[1]) > RIM_FT) {
                continue;
            }
            let texel = |axis: usize, side: u32| (((uv[axis] + uv[axis + 2] + uv[axis + 4]) / 3.0 * side as f32).floor().max(0.0) as u32).min(side - 1);
            let at = (texel(1, map.height) * map.width + texel(0, map.width)) as usize * 4 + 3;
            grip += 1;
            clear += (map.rgba[at] < 64) as usize;
        }
    }
    grip > 0 && clear * 2 > grip
}

fn is_needle(triangle: &[f32; 9]) -> bool {
    NEEDLE_HUBS.iter().any(|&[a, b, c]| triangle.as_chunks::<3>().0.iter().all(|&[x, y, z]| (x - a).abs() <= 0.047 && (-0.08..=0.225).contains(&(y - b)) && (z - c).abs() <= 0.06))
}

/// The dash's mesh without its small needles, and the needles as a mesh of their own.
fn split_needles(mesh: &ModelMesh) -> Option<[ModelMesh; 2]> {
    if art_stem(&mesh.texture_name) != DASH_STEM {
        return None;
    }
    let needle: Vec<bool> = mesh.positions.as_chunks::<9>().0.iter().map(is_needle).collect();
    if !needle.contains(&true) {
        return None;
    }
    let of = |which: bool, group_name: String| {
        let pick = |values: &[f32], per: usize| values.chunks_exact(per).zip(&needle).filter(|(_, n)| **n == which).flat_map(|(v, _)| v.iter().copied()).collect::<Vec<f32>>();
        ModelMesh { positions: pick(&mesh.positions, 9), normals: pick(&mesh.normals, 9), uvs: pick(&mesh.uvs, 6), group_name, ..mesh.clone() }
    };
    Some([of(false, mesh.group_name.clone()), of(true, AUXILIARY_NEEDLE.into())])
}

/// `prepareAtlasCockpit`: prepares such a cockpit's models and textures (`build_cockpit3d`) in place; any other cockpit
/// stays as it is, and a layout that draws another cab, wheel or lamp keeps what that one has.
pub fn prepare_atlas_cockpit(layout: &Layout, models: &mut [(String, Model)], textures: &mut Vec<Texture>) {
    if !is_atlas_cockpit(models) {
        return;
    }
    if models.iter().find(|(n, _)| n == WHEEL).is_some_and(|(_, m)| shine_reversed(m, textures)) {
        for t in textures.iter_mut().filter(|t| t.name.strip_suffix("_N").is_some_and(|s| ATLAS_STEMS.contains(&s))) {
            for px in t.rgba.as_chunks_mut::<4>().0 {
                px[3] = 255 - px[3];
            }
        }
    }
    let lamps: Vec<String> = layout.gear_lamps.iter().flatten().filter_map(|l| l.model.clone()).filter(|n| LAMPS.contains(&n.as_str())).collect();
    for (_, model) in models.iter_mut().filter(|(n, _)| lamps.contains(n)) {
        let Some(from) = model.meshes.first().map(|m| m.texture_name.clone()) else { continue };
        if !textures.iter().any(|t| t.name == LAMP_PICTURE) {
            // Its letter and ring are red on near black, so its red is how much of the print there is.
            let Some(mut grey) = textures.iter().find(|t| t.name == from).cloned() else { continue };
            for px in grey.rgba.as_chunks_mut::<4>().0 {
                (px[1], px[2]) = (px[0], px[0]);
            }
            textures.push(Texture { name: LAMP_PICTURE.into(), source: ArtSource::Generated, ..grey });
        }
        for mesh in model.meshes.iter_mut().filter(|m| m.texture_name == from) {
            mesh.texture_name = LAMP_PICTURE.into();
        }
    }
    for (_, cab) in models.iter_mut().filter(|(n, _)| n == CAB) {
        cab.meshes = std::mem::take(&mut cab.meshes).into_iter().flat_map(|m| split_needles(&m).map(Vec::from).unwrap_or_else(|| vec![m])).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::cockpit3d::check_layout;
    use openphotex::mtm::cpt::parse_cpt;

    fn mesh(texture: &str, at: &[[f32; 3]]) -> ModelMesh {
        let positions = at.iter().flat_map(|&[x, y, z]| [x, y, z, x + 0.02, y, z, x, y + 0.02, z]).collect();
        ModelMesh { texture_name: texture.into(), positions, normals: vec![0.0; at.len() * 9], uvs: vec![0.5; at.len() * 6], ..Default::default() }
    }
    fn picture(name: &str, texel: [u8; 4]) -> Texture {
        Texture { name: name.into(), width: 32, height: 32, rgba: texel.repeat(32 * 32), source: ArtSource::Png, has_alpha: false }
    }
    /// OpenMTM2 tests/cockpit3d.test.mjs `atlasCockpit`: a dash with one needle and one other face, a wheel's rim, a lamp.
    fn cockpit(grip: u8) -> (Layout, Vec<(String, Model)>, Vec<Texture>) {
        let model = |name: &str, meshes: Vec<ModelMesh>| (name.to_string(), Model { name: name.into(), meshes, ..Default::default() });
        let rim = ModelMesh { positions: vec![2.0, 0.0, 0.0, 0.0, 2.0, 0.0, -2.0, 0.0, 0.0], ..mesh("_DEFAULTW.RAW", &[[0.0; 3]]) };
        let layout = check_layout(&parse_cpt(b"VERSION = 1\r\nCAB = _DEFAULT_CP.BIN\r\nGEARLAMP_P = _DEFAULT_CPLP.BIN\r\nGEARLAMP_R = MINE.BIN\r\n")).unwrap();
        let needle = [3.27, 1.9, -4.82];
        let models = vec![
            model(CAB, vec![mesh("_DEFAULT1.RAW", &[needle, [0.0, 1.0, -4.0]]), mesh("_DEFAULTD.RAW", &[needle])]),
            model(WHEEL, vec![rim]),
            model("_DEFAULT_CPLP.BIN", vec![mesh("_DEFAULTL.RAW", &[[2.5, 0.85, -4.5]])]),
            model("MINE.BIN", vec![mesh("_DEFAULTL.RAW", &[[2.5, 0.85, -4.5]])]),
        ];
        let textures = vec![picture("_DEFAULTL.RAW", [200, 70, 30, 255]), picture("_DEFAULTW_N", [1, 2, 3, grip]), picture("_DEFAULT1_N", [1, 2, 3, 200]), picture("OTHER_N", [1, 2, 3, 200])];
        (layout, models, textures)
    }

    #[test]
    fn needles_are_a_mesh_and_a_lamp_shows_its_letter() {
        let (layout, mut models, mut textures) = cockpit(0);
        prepare_atlas_cockpit(&layout, &mut models, &mut textures);
        let cab: Vec<_> = models[0].1.meshes.iter().map(|m| (m.texture_name.as_str(), m.group_name.as_str(), m.positions.len() / 9)).collect();
        assert_eq!(cab, [("_DEFAULT1.RAW", "", 1), ("_DEFAULT1.RAW", AUXILIARY_NEEDLE, 1), ("_DEFAULTD.RAW", "", 1)]);
        assert_eq!(models[2].1.meshes[0].texture_name, LAMP_PICTURE);
        assert_eq!(textures.last().map(|t| (t.name.as_str(), &t.rgba[..4])), Some((LAMP_PICTURE, &[200, 200, 200, 255][..])));
        assert_eq!(models[3].1.meshes[0].texture_name, "_DEFAULTL.RAW", "another lamp is drawn as before");
        assert_eq!(textures[0].rgba[..4], [200, 70, 30, 255], "the picture the shift light uses stays");
    }

    #[test]
    fn a_reversed_shine_mask_is_turned_over() {
        let alphas = |grip| {
            let (layout, mut models, mut textures) = cockpit(grip);
            prepare_atlas_cockpit(&layout, &mut models, &mut textures);
            [1, 2, 3].map(|i| textures[i].rgba[3])
        };
        assert_eq!(alphas(0), [255, 55, 200]);
        assert_eq!(alphas(255), [255, 200, 200], "a file with the engine's sense stays");
    }

    #[test]
    fn another_cockpit_stays_as_it_is() {
        let (layout, mut models, mut textures) = cockpit(0);
        models[0].1.meshes.remove(0);
        let before = (models.clone(), textures.clone());
        prepare_atlas_cockpit(&layout, &mut models, &mut textures);
        assert!((models, textures) == before);
    }
}
