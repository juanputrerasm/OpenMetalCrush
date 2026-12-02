//! A truck's models for drawing and its figures for the simulation. Ports OpenMTM2 `src/worker/truck-build.js`
//! (`buildTruckRender`, `buildTrucks`, `mtm1TruckId`, `parseMtm1TruckId`, `mtm1Home`); another game's vehicle
//! (`<GAME>:<file>`) is built by `crate::foreign_truck`.
//!
//! `TRUCK\<name>.TRK` names the parts: the body `MODELS\<truckModelBaseName>.BIN`, the tires `<tireModelBaseName>16L`
//! and `16R` (Community Patch 3's per-corner `16FR` .. `16RL` where present; an MTM1 TRK names one whole tire model),
//! the axle and the drive shaft. The wheel anchors are the TRK's `static_bpos` values in body feet (FR, FL, RR, RL).
//!
//! Departures: OpenMTM2 keeps built trucks between builds (`cachedTruckRender`); nothing is kept here, each build
//! reads its trucks.

use crate::art::{load_art_texture, ArtOptions};
use crate::model::decode_model;
use crate::palette::PaletteResolver;
use crate::pod_set::PodSet;
use crate::render_data::{lamp_texture_key, Model, Texture, TruckLight, TruckPart, TruckRender};
use openphotex::pod::{normalize_pod_path, pod_path_title};
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use openphotex::truck::mtm_trk::{MtmTrkDialect, MTM_WHEEL_KEYS};
use openphotex_sim::evo::spec::EvoVehicleSpec;
use rayon::prelude::*;

/// A tire's size in feet (`tireSize`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TireSize {
    pub radius_ft: f64,
    pub width_ft: f64,
}

/// What the session reads of a truck model (`anchors`, `scrapePoints`, `tire`, `evoSpec`, `restHubs`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TruckSim {
    pub anchors: Vec<Option<[f64; 3]>>,
    pub scrape_points: Vec<[f64; 3]>,
    pub tire: Option<TireSize>,
    pub evo_spec: Option<EvoVehicleSpec>,
    pub rest_hubs: Option<Vec<[f64; 3]>>,
    /// "CPR", "EVO1", "EVO2", or `None` for an MTM truck.
    pub game: Option<String>,
}

/// A built truck: its figures, its parts (meshes name their textures by `texture_name`), and its textures.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BuiltTruck {
    pub sim: TruckSim,
    pub render: TruckRender,
    /// The truck's own textures by name (a truck's art is kept apart from the track's, as in the JS).
    pub textures: Vec<Texture>,
}

/// `MTM1:<file>` for an MTM1 truck kept apart (`mtm1TruckId`).
pub fn mtm1_truck_id(file: &str) -> String {
    format!("MTM1:{}", pod_path_title(file))
}

/// The file of an `MTM1:<file>` id (`parseMtm1TruckId`).
pub fn parse_mtm1_truck_id(id: &str) -> Option<String> {
    id.get(..5).filter(|p| p.eq_ignore_ascii_case("MTM1:")).map(|_| pod_path_title(&id[5..]))
}

/// The first mounted archive whose `TRUCK\<file>` is an MTM1 manifest (`mtm1Home`).
fn mtm1_home(vfs: &PodSet, file: &str) -> Option<String> {
    let path = normalize_pod_path(&format!("TRUCK\\{file}"));
    for mount in vfs.all_mounts() {
        let Some(entry) = mount.archive.entries.iter().find(|e| e.normalized_name == path) else { continue };
        let Ok(bytes) = mount.source.read(entry) else { continue };
        if let TruckManifest::Mtm(m) = parse_truck_manifest(&bytes, Some(file)) {
            if m.dialect == MtmTrkDialect::Mtm1 {
                return Some(mount.name.clone());
            }
        }
    }
    None
}

fn model(vfs: &PodSet, name: Option<&str>) -> Option<Model> {
    let name = name.filter(|n| !n.is_empty())?;
    let title = pod_path_title(name);
    let file = if title.ends_with(".BIN") { title } else { format!("{title}.BIN") };
    let bytes = vfs.read(&format!("MODELS\\{file}")).ok().flatten()?;
    decode_model(&bytes, &file, 1.0)
}

/// The race's trucks, built at once, in the order named, each file once (`buildTrucks`).
pub fn build_trucks(vfs: &PodSet, files: &[String], palettes: &PaletteResolver) -> Vec<(String, Option<BuiltTruck>)> {
    let mut fresh: Vec<String> = Vec::new();
    for f in files {
        let t = truck_key(f);
        if !fresh.contains(&t) {
            fresh.push(t);
        }
    }
    fresh.par_iter().map(|file| (file.clone(), build_truck_render(vfs, file, palettes))).collect()
}

/// A truck id as `buildTrucks` keys it: the path's title, upper case (a `<GAME>:` prefix kept).
pub fn truck_key(id: &str) -> String {
    pod_path_title(id)
}

/// The line that tells the player and the modder a truck was built without some of its files (OMC only:
/// `TruckRender::missing`), `None` when it has them all: "<name> (<id>) is missing MODELS\X.SMF, ART\Y.TIF".
pub fn missing_notice(truck: &TruckRender) -> Option<String> {
    if truck.missing.is_empty() {
        return None;
    }
    const SHOWN: usize = 4;
    let mut files = truck.missing.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if truck.missing.len() > SHOWN {
        files.push_str(&format!(" and {} more", truck.missing.len() - SHOWN));
    }
    let name = if truck.name.is_empty() || truck.name == truck.file { truck.file.clone() } else { format!("{} ({})", truck.name, truck.file) };
    Some(format!("{name} is missing {files}"))
}

/// Whether `key` (a truck's id) is told of for the first time in this run: the warning comes once per truck, however
/// many races and previews build it.
pub fn first_notice(key: &str) -> bool {
    static TOLD: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    TOLD.get_or_init(Default::default).lock().map(|mut t| t.insert(key.to_uppercase())).unwrap_or(false)
}

/// `buildTruckRender`: an MTM truck, an MTM1 one kept apart, or another game's vehicle.
pub fn build_truck_render(vfs: &PodSet, trk_name: &str, palettes: &PaletteResolver) -> Option<BuiltTruck> {
    if crate::foreign_truck::parse_foreign_truck_id(trk_name).is_some() {
        return crate::foreign_truck::build_foreign_truck_render(vfs, trk_name);
    }
    if let Some(file) = parse_mtm1_truck_id(trk_name) {
        let mut view = vfs.prefer_game("MTM1");
        if let Some(home) = mtm1_home(vfs, &file) {
            view = view.prefer_mount(&home);
        }
        let mut built = build_truck_render(&view, &file, &PaletteResolver::new(&view, "MTM1", None))?;
        built.render.file = mtm1_truck_id(&file);
        built.render.name = format!("{} (MTM1)", built.render.name);
        return Some(built);
    }
    let title = pod_path_title(trk_name);
    let path = if title.ends_with(".TRK") { format!("TRUCK\\{title}") } else { format!("TRUCK\\{title}.TRK") };
    let bytes = vfs.read(&path).ok().flatten()?;
    let TruckManifest::Mtm(manifest) = parse_truck_manifest(&bytes, Some(&title)) else { return None };
    let tire_base = manifest.tire_model_base_name.clone().unwrap_or_default();
    let names: Vec<(&str, Option<String>)> = vec![
        ("body", manifest.truck_model_base_name.clone()),
        ("tireLeft", Some(format!("{tire_base}16L"))),
        ("tireRight", Some(format!("{tire_base}16R"))),
        ("tireFR", Some(format!("{tire_base}16FR"))),
        ("tireFL", Some(format!("{tire_base}16FL"))),
        ("tireRR", Some(format!("{tire_base}16RR"))),
        ("tireRL", Some(format!("{tire_base}16RL"))),
        ("axle", manifest.axle_model_name.clone()),
        ("driveshaft", Some("DRVSHAFT".into())),
    ];
    let mut parts: Vec<(String, Option<Model>)> =
        names.par_iter().map(|(role, name)| (role.to_string(), model(vfs, name.as_deref()))).collect();
    let has = |parts: &[(String, Option<Model>)], role: &str| parts.iter().any(|(r, m)| r == role && m.is_some());
    if !has(&parts, "tireLeft") && !has(&parts, "tireRight") && !has(&parts, "tireFR") && !tire_base.is_empty() {
        let whole = model(vfs, Some(&tire_base));
        for (role, m) in parts.iter_mut() {
            if role == "tireLeft" || role == "tireRight" {
                *m = whole.clone();
            }
        }
    }
    let anchors: Vec<Option<[f64; 3]>> = MTM_WHEEL_KEYS
        .iter()
        .map(|key| manifest.wheel_anchors.0.iter().find(|(k, _)| k == key).map(|(_, v)| [v.x, v.y, v.z]))
        .collect();
    // Each texture the parts name, the first mesh to name it saying whether it is a cutout.
    let mut wanted: Vec<(String, bool)> = Vec::new();
    // The names first seen as a mesh's own texture (not an animation's later frame), which bring their normal map and
    // occlusion along (truck-build.js `maps: true`).
    let mut with_maps: Vec<String> = Vec::new();
    for (_, part) in &parts {
        for mesh in part.iter().flat_map(|m| &m.meshes) {
            for frame in mesh.texture_frames.iter().skip(1) {
                if !wanted.iter().any(|(n, _)| n == frame) {
                    wanted.push((frame.clone(), mesh.cutout));
                }
            }
            if !mesh.texture_name.is_empty() && !wanted.iter().any(|(n, _)| n == &mesh.texture_name) {
                wanted.push((mesh.texture_name.clone(), mesh.cutout));
                with_maps.push(mesh.texture_name.clone());
            }
        }
    }
    // The suspension parts drawn between the axles and the body (game/suspension.js) and their art.
    let suspension = match (&manifest.axlebar_offset, &manifest.driveshaft_pos) {
        (Some(a), Some(d)) => Some(crate::render_data::TruckSuspension {
            axlebar: [a.x, a.y, a.z],
            driveshaft: [d.x, d.y, d.z],
            shock_texture_name: manifest.shock_texture_name.clone().unwrap_or_else(|| "shock.raw".into()).to_uppercase(),
            bar_texture_name: manifest.bar_texture_name.clone().unwrap_or_else(|| "axlebar.raw".into()).to_uppercase(),
            ..Default::default()
        }),
        _ => None,
    };
    let suspension_art: Vec<(String, bool)> = suspension.iter().flat_map(|s| [(s.shock_texture_name.clone(), false), (s.bar_texture_name.clone(), false)]).collect();
    let mut textures: Vec<Texture> = wanted
        .iter()
        .chain(suspension_art.iter().filter(|(n, _)| !wanted.iter().any(|(w, _)| w == n)))
        .collect::<Vec<_>>()
        .par_iter()
        .filter_map(|(name, cutout)| {
            load_art_texture(vfs, name, Some(palettes), ArtOptions { cutout: *cutout, ..Default::default() }).map(|mut t| {
                t.name = name.clone();
                t
            })
        })
        .collect();
    // Each texture's Community Patch 3 normal map and occlusion (truck-build.js `loadNormalMap`, `loadAoMap`, as
    // `<stem>_N` and `<stem>_AO`, HD art only), which `link_model_textures` finds by name: the normal map's alpha is the
    // shine mask (track-scene.js `shineMask`), so a record's reflection is masked as OpenMTM2 masks it.
    let maps: Vec<Texture> = with_maps
        .par_iter()
        .flat_map_iter(|name| {
            let stem = crate::art::art_stem(name);
            ["_N", "_AO"].into_iter().filter_map(move |suffix| {
                if stem.is_empty() {
                    return None;
                }
                let key = format!("{stem}{suffix}");
                crate::art::hd_image(vfs, &key, crate::art::HD_TEXTURE_LIMIT).map(|(image, source)| Texture { name: key, width: image.width as u32, height: image.height as u32, rgba: image.rgba, source, has_alpha: true })
            })
        })
        .collect();
    textures.extend(maps);
    // The lamps (game/truck-lights.js): each with its lens bitmap and, when it throws a beam, the cone's texture.
    let lights: Vec<TruckLight> = manifest
        .lights
        .iter()
        .map(|l| {
            let pos = l.pos.as_ref().map(|p| [p.x, p.y, p.z]).unwrap_or([0.0; 3]);
            TruckLight {
                kind: l.light_type.unwrap_or(0.0) as i32,
                pos,
                radius: l.bitmap_radius.flatten().unwrap_or(0.0),
                heading: l.heading.unwrap_or(0.0),
                pitch: l.pitch.unwrap_or(0.0),
                spin: l.spin_speed.unwrap_or(0.0),
                cone_length: l.cone_length.unwrap_or(0.0),
                cone_base: l.cone_base_radius.unwrap_or(0.0),
                cone_rim: l.cone_rim_radius.unwrap_or(0.0),
                ms_on: l.ms_on.unwrap_or(0.0),
                ms_off: l.ms_off.unwrap_or(0.0),
                source: l.source_bitmap.clone().unwrap_or_default().to_uppercase(),
                cone_texture: l.cone_texture.clone().unwrap_or_default().to_uppercase(),
                ..Default::default()
            }
        })
        .collect();
    let mut light_names: Vec<String> = Vec::new();
    for l in &lights {
        for n in [l.source.clone(), if l.cone_length > 0.0 { l.cone_texture.clone() } else { String::new() }] {
            if !n.is_empty() && !light_names.contains(&n) {
                light_names.push(n);
            }
        }
    }
    // What the truck names and no archive has (`TruckRender::missing`): its body, its tires (none of the forms
    // looked for), the art its models name.
    let mut missing: Vec<String> = Vec::new();
    let model_file = |name: &str| {
        let title = pod_path_title(name);
        format!("MODELS\\{}", if title.ends_with(".BIN") { title } else { format!("{title}.BIN") })
    };
    if let Some(body) = manifest.truck_model_base_name.as_deref().filter(|n| !n.is_empty()) {
        if !has(&parts, "body") {
            missing.push(model_file(body));
        }
    }
    if !tire_base.is_empty() && !parts.iter().any(|(r, m)| r.starts_with("tire") && m.is_some()) {
        missing.push(model_file(&format!("{tire_base}16L")));
    }
    for (name, _) in &wanted {
        if !textures.iter().any(|t| &t.name == name) {
            missing.push(format!("ART\\{name}"));
        }
    }
    missing.sort();
    missing.dedup();
    textures.extend(light_names.par_iter().filter_map(|name| {
        load_art_texture(vfs, name, Some(palettes), ArtOptions::default()).map(|mut t| {
            t.name = lamp_texture_key(name);
            t
        })
    }).collect::<Vec<_>>());
    Some(BuiltTruck {
        sim: TruckSim {
            anchors: anchors.clone(),
            scrape_points: manifest.scrape_points.iter().map(|v| [v.x, v.y, v.z]).collect(),
            ..Default::default()
        },
        render: TruckRender {
            file: title,
            name: manifest.truck_name.clone(),
            game: None,
            parts: parts.into_iter().filter_map(|(role, m)| m.map(|model| TruckPart { role, model })).collect(),
            anchors,
            tire_lift: None,
            scrape_points: manifest.scrape_points.iter().map(|v| [v.x, v.y, v.z]).collect(),
            suspension,
            lights,
            cockpit: None,
            missing,
        },
        textures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_missing_files_are_worded_once_per_truck() {
        let mut t = TruckRender { file: "EVO2:HUMEVRE.TRK".into(), name: "GMC Hummer EV Rally Edition".into(), ..Default::default() };
        assert_eq!(missing_notice(&t), None);
        t.missing = vec!["MODELS\\CLASS3TIRE16L.SMF".into()];
        assert_eq!(missing_notice(&t).unwrap(), "GMC Hummer EV Rally Edition (EVO2:HUMEVRE.TRK) is missing MODELS\\CLASS3TIRE16L.SMF");
        t.missing = (0..6).map(|i| format!("ART\\T{i}.RAW")).collect();
        assert!(missing_notice(&t).unwrap().ends_with("ART\\T3.RAW and 2 more"));
        assert!(first_notice("test:once.trk"));
        assert!(!first_notice("TEST:ONCE.TRK"), "once per truck, whatever the case");
    }
}
