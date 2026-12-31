//! Community Patch 4's 3D cockpit for a truck (CP4_EXE_ANALYSIS.md 6), ported from OpenMTM2 `src/worker/cockpit3d.js`
//! (`resolveTruckCockpit`, `buildCockpit3d`).
//!
//! The default layout is `DATA\_DEFAULT_CP.CPT` with its models in `MODELS\` and its art in `ART\` (CP4's cockpit.pod,
//! which also holds the 2D cockpit's art). A truck's `.TRK` may name its own layout (`omc_rules::cockpit3d::
//! trk_cockpit_name`); which one it gets follows the engine's fallbacks (`resolve_cockpit`). The models are decoded as
//! a truck's are and their textures found as a truck's are (PNG, TGA, then RAW), with their normal and occlusion maps.

use omc_rules::truck_files::{trk_twin, truck_file_name};
use crate::art::{load_art_texture, ArtOptions};
use crate::model::decode_default_cockpit_model;
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::{Model, RenderData, Texture};
use omc_rules::cockpit3d::{check_layout, layout_models, resolve_cockpit, trk_cockpit_name, Layout, Resolved, DEFAULT_CPT};
use openphotex::mtm::cpt::parse_cpt;
use openphotex::pod::pod_path_title;
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use rayon::prelude::*;
use std::collections::HashMap;

/// A 3D cockpit ready to draw: the layout the rules chose, why, its models by name (upper case) and their textures.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cockpit3dBuild {
    pub layout: Layout,
    pub reason: String,
    pub models: Vec<(String, Model)>,
    pub textures: Vec<Texture>,
}

/// A 3D cockpit in a build's table: its models' meshes linked to the build's textures.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Cockpit3dRender {
    pub layout: Layout,
    pub reason: String,
    pub models: Vec<(String, Model)>,
}

impl Cockpit3dRender {
    pub fn model(&self, name: &str) -> Option<&Model> {
        self.models.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, m)| m)
    }
}

/// A .CPT checked, or `None` when it is missing or the engine refuses it (1..65536 bytes, VERSION 1).
fn read_layout(vfs: &PodSet, name: &str) -> Option<Layout> {
    let bytes = vfs.read(&format!("DATA\\{}", pod_path_title(name).to_uppercase())).ok().flatten()?;
    if bytes.is_empty() || bytes.len() > 65536 {
        return None;
    }
    check_layout(&parse_cpt(&bytes))
}

fn read_model(vfs: &PodSet, name: &str) -> Option<Model> {
    let key = name.to_uppercase();
    let bytes = vfs.read(&format!("MODELS\\{key}")).ok().flatten()?;
    decode_default_cockpit_model(&bytes, &key).filter(|m| !m.meshes.is_empty())
}

/// `resolveTruckCockpit`: the layout a truck's cockpit is drawn from (`resolve_cockpit`) and the models read.
pub fn resolve_truck_cockpit(vfs: &PodSet, trk_name: &str) -> (Resolved, HashMap<String, Model>) {
    let base = read_layout(vfs, DEFAULT_CPT);
    let file = pod_path_title(trk_name).to_uppercase();
    // A destructible truck names its cockpit as a TRK does; one built from its `.TRK` twin takes the twin's.
    let trk_file = truck_file_name(&file);
    let read = |name: &str| vfs.read(&format!("TRUCK\\{name}")).ok().flatten();
    let trk = read(&trk_file).or_else(|| read(&trk_twin(&trk_file)));
    let cluster = trk.as_ref().and_then(|b| match parse_truck_manifest(b, Some(&file)) {
        Ok(TruckManifest::Mtm(m)) => m.instrument_cluster.clone(),
        _ => None,
    });
    let named = trk_cockpit_name(trk.as_deref());
    let custom = match &named {
        Some(n) if pod_path_title(n).to_uppercase() != DEFAULT_CPT => read_layout(vfs, n),
        Some(_) => base.clone(),
        None => None,
    };
    // Every model either layout names, read at once, so the rules can ask which are there.
    let mut wanted = layout_models(base.as_ref());
    for m in layout_models(custom.as_ref()) {
        if !wanted.contains(&m) {
            wanted.push(m);
        }
    }
    let models: HashMap<String, Model> = wanted.par_iter().filter_map(|n| read_model(vfs, n).map(|m| (n.clone(), m))).collect();
    let resolved = resolve_cockpit(base.as_ref(), named.as_deref(), custom.as_ref(), cluster.as_deref(), &|n| models.contains_key(&n.to_uppercase()));
    (resolved, models)
}

/// `buildCockpit3d`: the 3D cockpit for `trk_name` (a truck's .TRK file), or `None` for the 2D one. Another game's
/// vehicle, or an MTM1 truck kept apart, keeps the 2D cockpit.
pub fn build_cockpit3d(vfs: &PodSet, trk_name: &str, palettes: &PaletteResolver) -> Option<Cockpit3dBuild> {
    if trk_name.is_empty() || crate::foreign_truck::parse_foreign_truck_id(trk_name).is_some() || crate::truck::parse_mtm1_truck_id(trk_name).is_some() {
        return None;
    }
    let (resolved, mut read) = resolve_truck_cockpit(vfs, trk_name);
    let layout = resolved.layout?;
    // Only the models the layout draws.
    let mut models: Vec<(String, Model)> = layout_models(Some(&layout)).into_iter().filter_map(|n| read.remove(&n).map(|m| (n, m))).collect();
    // Each texture the models name, the first mesh to name it saying whether it is a cutout.
    let mut wanted: Vec<(String, bool)> = Vec::new();
    for mesh in models.iter().flat_map(|(_, m)| &m.meshes) {
        for name in mesh.texture_frames.iter().skip(1).chain(std::iter::once(&mesh.texture_name)) {
            if !name.is_empty() && !wanted.iter().any(|(n, _)| n == name) {
                wanted.push((name.clone(), mesh.cutout));
            }
        }
    }
    let mut textures: Vec<Texture> = wanted
        .par_iter()
        .filter_map(|(name, cutout)| {
            load_art_texture(vfs, name, Some(palettes), ArtOptions { cutout: *cutout, ..Default::default() }).map(|mut t| {
                t.name = name.clone();
                t
            })
        })
        .collect();
    // Their Community Patch 3 normal maps and occlusion, as `<stem>_N` and `<stem>_AO` (`link_model_textures`).
    let mut stems: Vec<String> = models.iter().flat_map(|(_, m)| &m.meshes).map(|m| crate::art::art_stem(&m.texture_name)).filter(|s| !s.is_empty()).collect();
    stems.sort();
    stems.dedup();
    let maps: Vec<Texture> = stems
        .par_iter()
        .flat_map_iter(|stem| ["_N", "_AO"].map(|suffix| format!("{stem}{suffix}")))
        .filter_map(|name| crate::art::hd_image(vfs, &name, crate::art::HD_TEXTURE_LIMIT).map(|(image, source)| Texture { name, width: image.width as u32, height: image.height as u32, rgba: image.rgba, source, has_alpha: true }))
        .collect();
    textures.extend(maps);
    crate::cockpit_atlas::prepare_atlas_cockpit(&layout, &mut models, &mut textures);
    Some(Cockpit3dBuild { layout, reason: resolved.reason, models, textures })
}

/// Puts a built cockpit's textures in the build's table and its models' meshes on them; returns its index in
/// `render.cockpits`.
pub fn add_cockpit(render: &mut RenderData, built: Cockpit3dBuild) -> usize {
    let mut scope = HashMap::new();
    for t in built.textures {
        scope.insert(t.name.clone(), render.textures.len());
        render.textures.push(t);
    }
    let mut models = built.models;
    for (_, m) in &mut models {
        crate::track::link_model_textures(m, &scope);
    }
    render.cockpits.push(Cockpit3dRender { layout: built.layout, reason: built.reason, models });
    render.cockpits.len() - 1
}

/// Each built truck's 3D cockpit (`cockpit3dOf`, read for every truck of the race at once): `TruckRender::cockpit`
/// set where it has one, trucks with the same layout sharing it. Returns how many trucks have one.
pub fn add_truck_cockpits(vfs: &PodSet, render: &mut RenderData, palettes: &PaletteResolver) -> usize {
    let files: Vec<String> = render.trucks.iter().map(|t| t.file.clone()).collect();
    let built: Vec<Option<Cockpit3dBuild>> = files.par_iter().map(|f| build_cockpit3d(vfs, f, palettes)).collect();
    let mut count = 0;
    let mut layouts: Vec<(Layout, usize)> = Vec::new();
    for (i, b) in built.into_iter().enumerate() {
        let Some(b) = b else { continue };
        let k = match layouts.iter().find(|(l, _)| *l == b.layout) {
            Some((_, k)) => *k,
            None => {
                let layout = b.layout.clone();
                let k = add_cockpit(render, b);
                layouts.push((layout, k));
                k
            }
        };
        render.trucks[i].cockpit = Some(k);
        count += 1;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The install's cockpit.pod: the default layout and its models (skipped without the game).
    #[test]
    fn the_install_default_cockpit() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let folder = root.join("mtm2");
        if !folder.join("POD.INI").exists() {
            return;
        }
        let vfs = crate::install::mount_install(&folder).unwrap().pods;
        let Some(base) = read_layout(&vfs, DEFAULT_CPT) else { return };
        assert_eq!(base.cab.as_deref(), Some("_DEFAULT_CP.BIN"));
        let (resolved, models) = resolve_truck_cockpit(&vfs, "BIGFOOT.TRK");
        assert!(models.contains_key("_DEFAULT_CP.BIN"));
        let palettes = PaletteResolver::new(&vfs, "MTM2", None);
        let built = build_cockpit3d(&vfs, "BIGFOOT.TRK", &palettes);
        assert_eq!(built.is_some(), resolved.layout.is_some(), "{}", resolved.reason);
        assert!(build_cockpit3d(&vfs, "CPR:DAVIS.CAR", &palettes).is_none(), "another game's vehicle keeps the 2D cockpit");
    }
}
