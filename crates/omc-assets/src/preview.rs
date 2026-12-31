//! Trucks for the menus' previews, ported from OpenMTM2 `src/worker/preview-build.js` (`buildTruckPreview`) and
//! `src/worker/vehicle-models.js` (`loadVehicleModels`): the trucks' models and textures, the mini garage they stand in
//! (`MODELS\GARAGE.BIN`, ART\GARAGE1 to GARAGE4) and the winner's globe and crown (`MODELS\WINNER.BIN`).
//!
//! The browser gives each preview a canvas and a scene of its own; here one render data holds them all for the one
//! renderer: the garage at the origin in its own axes, the globe and crown away from it at `WINNER_AT` (out of the
//! garage camera's sight), and each truck asked for. The app stands a truck in the garage or on the globe.

use crate::art::{load_art_texture, ArtOptions};
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::{to_scene_matrix, ObjectKind, PlacedObject, RenderData};
use crate::track::{add_truck, link_model_textures};
use crate::truck::build_truck_render;
use std::collections::HashMap;

/// Where the globe and crown stand, game feet: far enough from the mini garage that neither camera sees the other's.
pub const WINNER_AT: [f64; 3] = [1000.0, 0.0, 0.0];
/// The SIT index the globe is moved by (it turns with the truck on it, `stage.rotation.y`).
pub const WINNER_INDEX: usize = 0;

/// What the previews' render data holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreviewLayout {
    /// The trucks asked for that built, by file, with their index in `RenderData::trucks`.
    pub trucks: Vec<(String, usize)>,
    pub garage: bool,
    pub winner: bool,
    /// The mini garage's box in game feet, its least and greatest corner (OMC only: the Driver Check-in preview's
    /// zoom keeps the camera inside it).
    pub room: Option<[[f64; 3]; 2]>,
}

/// A model's box in game feet: its vertices (scene frame, z the other way) placed at `pos`.
fn model_box(model: &crate::render_data::Model, pos: [f64; 3]) -> Option<[[f64; 3]; 2]> {
    let mut b: Option<[[f64; 3]; 2]> = None;
    for v in model.meshes.iter().flat_map(|m| m.positions.as_chunks::<3>().0.iter()) {
        let p = [v[0] as f64 + pos[0], v[1] as f64 + pos[1], -(v[2] as f64) + pos[2]];
        let e = b.get_or_insert([p, p]);
        for k in 0..3 {
            e[0][k] = e[0][k].min(p[k]);
            e[1][k] = e[1][k].max(p[k]);
        }
    }
    b
}

/// `loadVehicleModels` for one model, placed in `render` at `pos` (game frame); true when it was there to load.
fn add_model(vfs: &PodSet, palettes: &PaletteResolver, render: &mut RenderData, file: &str, pos: [f64; 3], sit_index: Option<usize>) -> bool {
    let Some(mut model) = vfs.read(&format!("MODELS\\{file}")).ok().flatten().and_then(|b| crate::model::decode_model(&b, file, 1.0)) else { return false };
    if model.meshes.is_empty() {
        return false;
    }
    let mut own = HashMap::new();
    for mesh in &model.meshes {
        let names: Vec<String> = if mesh.texture_frames.is_empty() { vec![mesh.texture_name.clone()] } else { mesh.texture_frames.clone() };
        for n in names.into_iter().filter(|n| !n.is_empty()) {
            if let std::collections::hash_map::Entry::Vacant(e) = own.entry(n.clone()) {
                if let Some(mut t) = load_art_texture(vfs, &n, Some(palettes), ArtOptions { cutout: mesh.cutout, ..Default::default() }) {
                    t.name = n;
                    e.insert(render.textures.len());
                    render.textures.push(t);
                }
            }
        }
    }
    link_model_textures(&mut model, &own);
    render.models.push(model);
    let id = render.models.len() - 1;
    render.objects.push(PlacedObject {
        model: id,
        kind: ObjectKind::Stadium,
        sit_index,
        matrix: to_scene_matrix(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], &pos),
        billboard: false,
        forest: false,
        tree: None,
        moving: sit_index.is_some(),
        crush: None,
        frame_seconds: None,
        far: None,
        tilt: None,
    });
    true
}

/// The trucks `files` (those that build), the mini garage, and with `winner` the globe and crown.
pub fn truck_previews(vfs: &PodSet, files: &[&str], winner: bool) -> (RenderData, PreviewLayout) {
    let palettes = PaletteResolver::new(vfs, "MTM2", None);
    let mut r = RenderData { game: "MTM2".into(), world_ft: 8192.0, ..Default::default() };
    let mut layout = PreviewLayout { garage: add_model(vfs, &palettes, &mut r, "GARAGE.BIN", [0.0; 3], None), ..Default::default() };
    if layout.garage {
        layout.room = r.models.last().and_then(|m| model_box(m, [0.0; 3]));
    }
    if winner {
        layout.winner = add_model(vfs, &palettes, &mut r, "WINNER.BIN", WINNER_AT, Some(WINNER_INDEX));
    }
    for f in files {
        if layout.trucks.iter().any(|(t, _)| t == f) {
            continue;
        }
        if let Some(built) = build_truck_render(vfs, f, &palettes) {
            let i = add_truck(&mut r, built);
            layout.trucks.push((f.to_string(), i));
        }
    }
    (r, layout)
}

/// The truck `file` alone in its garage, or `None` when it does not build.
pub fn truck_preview(vfs: &PodSet, file: &str) -> Option<RenderData> {
    let (r, layout) = truck_previews(vfs, &[file], false);
    (!layout.trucks.is_empty()).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_garage_the_globe_and_two_trucks() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let Ok(install) = crate::install::mount_install(&root.join("mtm2")) else { return };
        if install.pods.find("MODELS\\GARAGE.BIN").is_none() {
            return;
        }
        let (r, layout) = truck_previews(&install.pods, &["BIGFOOT.TRK", "BIGFOOT.TRK", "NOPE.TRK"], true);
        assert!(layout.garage);
        let room = layout.room.expect("the garage's box");
        // MONSTER_EXE_ANALYSIS.md: a room about 48 x 48 x 24 ft, the truck's stand inside it.
        assert!(room[1][0] - room[0][0] > 30.0 && room[1][2] - room[0][2] > 30.0, "{room:?}");
        assert_eq!(layout.trucks.len(), 1);
        assert_eq!(r.trucks.len(), 1);
        assert_eq!(r.objects.len(), 1 + layout.winner as usize);
        if layout.winner {
            assert_eq!(r.objects[1].sit_index, Some(WINNER_INDEX));
        }
    }
}
