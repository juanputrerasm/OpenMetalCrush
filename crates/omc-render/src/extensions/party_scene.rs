//! What an extension adds to the drawn track, ported from OpenMTM2 `src/render/extensions/party-scene.js`
//! (docs/EXTENSIONS.md): Hockey's boards round the rink, white with a rail along the top, and its two goal frames tinted
//! in the teams' colours; Soccer's goal posts in the teams' colours and the walls that keep the ball on the pitch, drawn
//! as faint glass. The race and its replay both draw them, from the rink or pitch the race was played on (the race's
//! `dress`: `{ mode, rink: { boards, ballWalls, goals } }`, omc-rules `extensions::hockey::Rink` as JSON).

use super::gpu::{LitInstance, Mesh};
use super::srgb;
use crate::frame::to_scene_matrix;
use glam::Mat4;
use omc_rules::extensions::teams::TEAM_COLOURS;
use serde_json::Value;

/// The rail along the boards' top, feet (`RAIL_FT`).
pub const RAIL_FT: f64 = 0.6;
const BOARD: [u8; 3] = [0xf2, 0xf2, 0xee];
const RAIL: [u8; 3] = [0x1d, 0x3f, 0x9a];

/// The dressing of a rink or pitch: the boards and rails (lit), the ball's walls (glass) and the goals' tints (each
/// object's SIT index and its team's colour).
#[derive(Debug, Clone, Default)]
pub struct Dressing {
    pub lit: Vec<(Mesh, LitInstance)>,
    pub glass: Vec<LitInstance>,
    pub tints: Vec<(i64, [u8; 3])>,
}

fn place(pos: [f64; 3], size: [f64; 3], psi: f64, colour: [f32; 4]) -> LitInstance {
    let mut rotation = [0.0; 9];
    openphotex_sim::mtm2::euler_to_matrix(0.0, 0.0, psi, &mut rotation);
    let m = to_scene_matrix(&rotation, pos) * Mat4::from_scale(glam::Vec3::new(size[0] as f32, size[1] as f32, size[2] as f32));
    LitInstance { model: m.to_cols_array(), colour }
}

fn triple(v: Option<&Value>) -> Option<[f64; 3]> {
    let a = v?.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn walls(v: Option<&Value>) -> Vec<([f64; 3], [f64; 3], f64)> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|b| Some((triple(b.get("pos"))?, triple(b.get("size"))?, b.get("psi").and_then(Value::as_f64).unwrap_or(0.0)))).collect())
        .unwrap_or_default()
}

fn hex(c: &str) -> [u8; 3] {
    let v = u32::from_str_radix(c.trim_start_matches('#'), 16).unwrap_or(0xffffff);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// Dress the track for `dress` (`dressExtension`): anything but Hockey or Soccer with a rink adds nothing.
pub fn dress_extension(dress: Option<&Value>) -> Dressing {
    let Some(d) = dress else { return Dressing::default() };
    let mode = d.get("mode").and_then(Value::as_str).unwrap_or("");
    let Some(rink) = d.get("rink").filter(|r| r.is_object() && (mode == "hockey" || mode == "soccer")) else { return Dressing::default() };
    let mut out = Dressing::default();
    let (board, rail) = (srgb(BOARD, 1.0), srgb(RAIL, 1.0));
    for (pos, size, psi) in walls(rink.get("boards")) {
        let [x, y, z] = pos;
        let [w, h, l] = size;
        out.lit.push((Mesh::Box, place([x, y - RAIL_FT / 2.0, z], [w, h - RAIL_FT, l], psi, board)));
        out.lit.push((Mesh::Box, place([x, y + h / 2.0 - RAIL_FT / 2.0, z], [w + 0.4, RAIL_FT, l], psi, rail)));
    }
    for (pos, size, psi) in walls(rink.get("ballWalls")) {
        out.glass.push(place(pos, size, psi, srgb([255, 255, 255], 0.08)));
    }
    // The goals tinted in their teams' colours (`tintObjects`): a goal's own tint list (Soccer's posts) or its frame.
    for g in rink.get("goals").and_then(Value::as_array).into_iter().flatten() {
        let team = g.get("team").and_then(Value::as_u64).unwrap_or(0) as usize;
        let colour = hex(TEAM_COLOURS.get(team).copied().unwrap_or("#ffffff"));
        let objects: Vec<i64> = match g.get("tint").and_then(Value::as_array) {
            Some(list) => list.iter().filter_map(Value::as_i64).collect(),
            None => g.get("sitIndex").and_then(Value::as_i64).into_iter().collect(),
        };
        out.tints.extend(objects.into_iter().map(|i| (i, colour)));
    }
    out
}

/// The boards and rails as placed models of the track (party-scene.js's `Mesh`es in the scene, `castShadow` and
/// `receiveShadow`): a unit box a colour, each board a placement scaled to its size, so they are lit, cast and take the
/// sun's shadow, and are culled, as the world is. Added to the scene before the track is loaded.
pub fn board_models(d: &Dressing) -> Vec<crate::scene::PlacedModel> {
    use crate::scene::{Lighting, Material, MeshPart, PlacedModel, Placement, SceneMesh};
    let v = super::gpu::mesh_vertices(Mesh::Box);
    let mesh = |colour: [u8; 4]| SceneMesh {
        positions: v.iter().flat_map(|p| p.pos).collect(),
        normals: v.iter().flat_map(|p| p.normal).collect(),
        uvs: Vec::new(),
        colors: Vec::new(),
        indices: (0..v.len() as u32).collect(),
        parts: vec![MeshPart { first_index: 0, index_count: v.len() as u32, material: Material { color: colour, lighting: Lighting::Flat, ..Default::default() } }],
    };
    let mut out: Vec<PlacedModel> = Vec::new();
    for (colour, rgb) in [(srgb(BOARD, 1.0), BOARD), (srgb(RAIL, 1.0), RAIL)] {
        let placements: Vec<Placement> = d.lit.iter().filter(|(_, i)| i.colour == colour).map(|(_, i)| Placement { matrix: i.model, sit_index: None, local_scale: [1.0; 3] }).collect();
        if !placements.is_empty() {
            out.push(PlacedModel { mesh: mesh([rgb[0], rgb[1], rgb[2], 255]), placements, facing: false, keyframes: None });
        }
    }
    out
}

/// Tint placed objects (render/track-scene.js `tintObjects`): each `(SIT index, colour)` object's model takes a grey copy
/// of its pictures (`greyMap`: half to full brightness by the texel's luma), every placement of that model with it, and
/// the tinted placement its colour (three.js's instance colour, white for the others): here the tinted placement
/// becomes a model of its own whose parts' colour is the tint. Done before the track is loaded.
pub fn tint_objects(scene: &mut crate::scene::TrackScene, tints: &[(i64, [u8; 3])]) {
    use crate::scene::{PlacedModel, TextureRef};
    if tints.is_empty() {
        return;
    }
    let mut greyed: Vec<(TextureRef, TextureRef)> = Vec::new();
    let mut added: Vec<PlacedModel> = Vec::new();
    for k in 0..scene.objects.len() {
        let mine: Vec<(usize, [u8; 3])> = scene.objects[k]
            .placements
            .iter()
            .enumerate()
            .filter_map(|(p, pl)| tints.iter().find(|t| Some(t.0) == pl.sit_index).map(|t| (p, t.1)))
            .collect();
        if mine.is_empty() {
            continue;
        }
        // The model's pictures grey, once each (`greyMap`), with a texture cycle's frames.
        for part in scene.objects[k].mesh.parts.iter_mut() {
            let Some(t) = part.material.texture else { continue };
            let grey = match greyed.iter().find(|g| g.0 == t) {
                Some(g) => g.1,
                None => {
                    let Some(array) = scene.textures.arrays.get_mut(t.array as usize) else { continue };
                    let frames = part.material.frames.max(1) as u32;
                    let first = array.layers.len() as u32;
                    for f in 0..frames {
                        let Some(src) = array.layers.get((t.layer + f) as usize) else { break };
                        let mut px = src.clone();
                        for c in px.as_chunks_mut::<4>().0 {
                            let luma = 0.299 * c[0] as f64 + 0.587 * c[1] as f64 + 0.114 * c[2] as f64;
                            let v = (128.0 + luma / 2.0).min(255.0) as u8;
                            c[0] = v;
                            c[1] = v;
                            c[2] = v;
                        }
                        array.layers.push(px);
                    }
                    let g = TextureRef { array: t.array, layer: first };
                    greyed.push((t, g));
                    g
                }
            };
            part.material.texture = Some(grey);
        }
        // Each tinted placement as a model of its own in its team's colour.
        for &(p, colour) in mine.iter().rev() {
            let placement = scene.objects[k].placements.remove(p);
            let mut mesh = scene.objects[k].mesh.clone();
            for part in mesh.parts.iter_mut() {
                let c = part.material.color;
                part.material.color = [(c[0] as u32 * colour[0] as u32 / 255) as u8, (c[1] as u32 * colour[1] as u32 / 255) as u8, (c[2] as u32 * colour[2] as u32 / 255) as u8, c[3]];
            }
            added.push(PlacedModel { mesh, placements: vec![placement], facing: scene.objects[k].facing, keyframes: scene.objects[k].keyframes.clone() });
        }
    }
    scene.objects.extend(added);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hockey_s_boards_get_a_rail_and_its_goals_their_teams_colours() {
        let dress = json!({ "mode": "hockey", "rink": {
            "boards": [{ "from": [0, 0], "to": [10, 0], "pos": [5, 2, 0], "size": [1, 4, 10], "psi": 0 }],
            "goals": [{ "team": 0, "sitIndex": 12 }, { "team": 1, "sitIndex": 13 }],
        } });
        let d = dress_extension(Some(&dress));
        assert_eq!(d.lit.len(), 2);
        // The board's top under the rail, the rail on top, both centred on the board's place (z mirrored).
        let rail = Mat4::from_cols_array(&d.lit[1].1.model);
        assert!((rail.w_axis.y - (2.0 + 2.0 - 0.3)).abs() < 1e-5);
        assert_eq!(d.tints, vec![(12, hex(TEAM_COLOURS[0])), (13, hex(TEAM_COLOURS[1]))]);
        assert!(d.glass.is_empty());
        let soccer = json!({ "mode": "soccer", "rink": { "boards": [], "ballWalls": [{ "pos": [0, 5, 0], "size": [1, 10, 50], "psi": 1 }], "goals": [{ "team": 1, "tint": [4, 5] }] } });
        let s = dress_extension(Some(&soccer));
        assert_eq!(s.glass.len(), 1);
        assert!((s.glass[0].colour[3] - 0.08).abs() < 1e-6);
        assert_eq!(s.tints.len(), 2);
        assert!(dress_extension(Some(&json!({ "mode": "tag" }))).lit.is_empty());
    }

    #[test]
    fn a_tinted_goal_is_a_model_of_its_own_in_its_colour_over_a_grey_picture() {
        use crate::scene::{Material, MeshPart, PlacedModel, Placement, SceneMesh, TextureArray, TextureRef, TrackScene};
        let mut scene = TrackScene::default();
        scene.textures.arrays.push(TextureArray { width: 1, height: 1, layers: vec![vec![255, 0, 0, 255]] });
        let part = MeshPart { first_index: 0, index_count: 3, material: Material { texture: Some(TextureRef { array: 0, layer: 0 }), color: [255; 4], ..Default::default() } };
        let place = |i: i64| Placement { matrix: Mat4::IDENTITY.to_cols_array(), sit_index: Some(i), local_scale: [1.0; 3] };
        scene.objects.push(PlacedModel { mesh: SceneMesh { parts: vec![part], ..Default::default() }, placements: vec![place(1), place(2), place(3)], facing: false, keyframes: None });
        tint_objects(&mut scene, &[(1, [255, 68, 54]), (3, [63, 140, 255])]);
        assert_eq!(scene.objects.len(), 3);
        assert_eq!(scene.objects[0].placements.len(), 1);
        // Red's luma: 128 + 76 / 2.
        assert_eq!(scene.textures.arrays[0].layers[1], vec![166, 166, 166, 255]);
        assert!(scene.objects.iter().all(|o| o.mesh.parts[0].material.texture == Some(TextureRef { array: 0, layer: 1 })));
        let colours: Vec<[u8; 4]> = scene.objects[1..].iter().map(|o| o.mesh.parts[0].material.color).collect();
        assert!(colours.contains(&[255, 68, 54, 255]) && colours.contains(&[63, 140, 255, 255]));
    }
}
