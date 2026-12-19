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
use crate::render_data::{lamp_texture_key, ArtSource, Model, Texture, TruckLight, TruckPart, TruckRender};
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
    let mut lights: Vec<TruckLight> = manifest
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
    // Custom Patch: MTM1 manifests predate the TRK lamp records. Add only missing legacy lamps,
    // leaving explicit light definitions and the other games' trucks untouched.
    let synthesized = if manifest.dialect == MtmTrkDialect::Mtm1 && lights.is_empty() {
        if let Some(body) = parts.iter().find(|(role, _)| role == "body").and_then(|(_, m)| m.as_ref()) {
            lights = mtm1_lamps(body, &manifest.truck_name);
        }
        !lights.is_empty()
    } else {
        false
    };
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
    // Legacy fallback lamps use the installed MTM2 lamp art, with its own palettes.
    // A standalone MTM1 install can still display them using simple generated glow textures.
    let lamp_vfs = synthesized.then(|| vfs.scoped(vfs.family()).prefer_game("MTM2"));
    let lamp_palettes = lamp_vfs.as_ref().map(|view| PaletteResolver::new(view, "MTM2", None));
    textures.extend(light_names.par_iter().filter_map(|name| {
        let mut t = match (&lamp_vfs, &lamp_palettes) {
            (Some(view), Some(p)) => load_art_texture(view, name, Some(p), ArtOptions::default())
                .or_else(|| Some(generated_mtm1_lamp_art(name))),
            _ => load_art_texture(vfs, name, Some(palettes), ArtOptions::default()),
        }?;
        t.name = lamp_texture_key(name);
        Some(t)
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
            driver_head: None,
        },
        textures,
    })
}

/// Intersect a line along the body axis with the visible body triangles at (x,y).
/// Models store scene z, but TRK lamps use game z. Put the lamp just outside the outermost face.
fn lamp_surface_z(body: &Model, x: f64, y: f64, front: bool) -> Option<f64> {
    let mut outer: Option<f64> = None;
    for mesh in &body.meshes {
        for tri in mesh.positions.chunks_exact(9) {
            let a = [tri[0] as f64, tri[1] as f64];
            let b = [tri[3] as f64 - a[0], tri[4] as f64 - a[1]];
            let c = [tri[6] as f64 - a[0], tri[7] as f64 - a[1]];
            let det = b[0] * c[1] - b[1] * c[0];
            if !det.is_finite() || det.abs() < 1e-8 {
                continue;
            }
            let dx = x - a[0];
            let dy = y - a[1];
            let u = (dx * c[1] - dy * c[0]) / det;
            let v = (b[0] * dy - b[1] * dx) / det;
            if u < -1e-6 || v < -1e-6 || u + v > 1.0 + 1e-6 {
                continue;
            }
            let z = -((1.0 - u - v) * tri[2] as f64 + u * tri[5] as f64 + v * tri[8] as f64);
            if z.is_finite() && outer.is_none_or(|old| if front { z > old } else { z < old }) {
                outer = Some(z);
            }
        }
    }
    outer.map(|z| z + if front { 0.20 } else { -0.20 })
}

/// Approximate paired lamp anchors from the original MTM1 body geometry, not from the longer MTM2 bodies.
/// Each stock profile is (head x, head y, tail x, tail y), in body feet. Renamed MTM1 pack models
/// use the same anchors. Other MTM1 trucks get bounds-based estimates, fitted to the actual body surface.
fn mtm1_lamps(body: &Model, truck_name: &str) -> Vec<TruckLight> {
    let Some(bounds) = body.bounds else { return Vec::new() };
    let span = std::array::from_fn::<_, 3, _>(|i| bounds.max[i] - bounds.min[i]);
    if span.iter().any(|&d| !d.is_finite() || d <= 0.0) {
        return Vec::new();
    }
    let stem = body.name.trim_end_matches(".BIN");
    let stem = stem.strip_prefix("MTM1").unwrap_or(stem);
    let profile = match stem {
        "BEARFOOT" | "RAMPAGE" => Some((2.35, 1.10, 3.00, 1.65)),
        "BIGFOOT" | "OVERKILL" => Some((2.30, 1.50, 2.93, 1.65)),
        "BOOGEY" => Some((2.64, 1.10, 2.90, 1.35)),
        "CRUSHER" => Some((2.40, 1.00, 2.82, 1.48)),
        "GRAVE" | "DIGGER" => Some((2.48, 1.10, 2.70, 1.25)),
        "MONSTER" => Some((2.45, 1.00, 2.85, 1.48)),
        "POWERBIG" | "WILDFOOT" => Some((2.50, 1.45, 2.88, 1.60)),
        "SAMSON" => Some((2.35, 1.00, 2.82, 1.48)),
        "SNAKEBIT" | "SNAKEBITE" => Some((0.64, 1.18, 2.78, 1.50)),
        _ => None,
    };
    let name = truck_name.to_ascii_uppercase();
    let red_head = matches!(stem, "GRAVE" | "DIGGER") || name.contains("GRAVE DIGGER");
    let center_x = (bounds.min[0] + bounds.max[0]) * 0.5;
    let mid_y = bounds.min[1] + span[1] * 0.55;
    let mut lights = Vec::with_capacity(4);
    for front in [true, false] {
        let (guess_x, guess_y) = profile
            .map(|(hx, hy, tx, ty)| if front { (hx, hy) } else { (tx, ty) })
            .unwrap_or((span[0] * if front { 0.37 } else { 0.44 }, mid_y));
        // For an altered or unknown body, try nearby points rather than placing lights in midair.
        let candidates = [(guess_x, guess_y), (span[0] * 0.37, mid_y),
            (span[0] * 0.30, mid_y), (span[0] * 0.30, bounds.min[1] + span[1] * 0.47)];
        let end = if front { bounds.max[2] } else { bounds.min[2] };
        let pair = candidates.into_iter().find_map(|(dx, y)| {
            let left = center_x - dx;
            let right = center_x + dx;
            let zl = lamp_surface_z(body, left, y, front)?;
            let zr = lamp_surface_z(body, right, y, front)?;
            ((zl - end).abs() <= span[2] * 0.25 && (zr - end).abs() <= span[2] * 0.25)
                .then_some([[left, y, zl], [right, y, zr]])
        });
        if let Some(pair) = pair {
            for pos in pair {
                lights.push(TruckLight {
                    kind: if front { 0 } else { 1 },
                    pos,
                    radius: if front { 1.15 } else { 0.87 },
                    heading: if front { 0.0 } else { std::f64::consts::PI },
                    cone_length: if front { 75.0 } else { 0.0 },
                    cone_base: if front { 0.7 } else { 0.0 },
                    cone_rim: if front { 11.0 } else { 0.0 },
                    source: if front && !red_head { "HEADLITE.RAW" } else { "BRAKLITE.RAW" }.into(),
                    cone_texture: if !front { "" } else if red_head { "REDFUZZ.RAW" } else { "LITEFUZZ.RAW" }.into(),
                    ..Default::default()
                });
            }
        }
    }
    lights
}

/// Original procedural glow, only used when the installed game has no corresponding lamp artwork.
/// The additive renderer treats black as no light. Cones are already faded along their length by the shader.
fn generated_mtm1_lamp_art(name: &str) -> Texture {
    let size = 32u32;
    let red = matches!(name, "BRAKLITE.RAW" | "REDFUZZ.RAW");
    let beam = name.ends_with("FUZZ.RAW");
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f64 + 0.5) * 2.0 / size as f64 - 1.0;
            let dy = (y as f64 + 0.5) * 2.0 / size as f64 - 1.0;
            let fade = if beam { 0.5 } else { (1.0 - dx.hypot(dy)).max(0.0).powi(2) };
            let value = (255.0 * fade) as u8;
            rgba.extend_from_slice(&[value, if red { 0 } else { value }, if red { 0 } else { value }, 255]);
        }
    }
    Texture { name: name.into(), width: size, height: size, rgba, source: ArtSource::Generated, has_alpha: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtm1_lamps_share_the_body_axis_not_the_mirrored_scene_axis() {
        use crate::render_data::{Bounds, ModelMesh};
        let mut positions = Vec::new();
        for z in [-8.0, 6.0] {
            positions.extend_from_slice(&[
                -3.0, 0.0, z, 3.0, 0.0, z, 3.0, 3.0, z,
                -3.0, 0.0, z, 3.0, 3.0, z, -3.0, 3.0, z,
            ]);
        }
        let body = Model {
            name: "MTM1GRAVE.BIN".into(),
            bounds: Some(Bounds { min: [-3.0, 0.0, -6.0], max: [3.0, 3.0, 8.0] }),
            meshes: vec![ModelMesh { positions, ..Default::default() }],
            ..Default::default()
        };
        let lamps = mtm1_lamps(&body, "Grave Digger");
        assert_eq!(lamps.len(), 4);
        for l in &lamps[..2] {
            assert_eq!(l.kind, 0);
            assert!((l.pos[2] - 8.2).abs() < 1e-6);
            assert_eq!(l.cone_texture, "REDFUZZ.RAW");
            assert_eq!(l.source, "BRAKLITE.RAW");
            assert_eq!(l.cone_length, 75.0);
        }
        for l in &lamps[2..] {
            assert_eq!(l.kind, 1);
            assert!((l.pos[2] + 6.2).abs() < 1e-6);
            assert_eq!(l.heading, std::f64::consts::PI);
            assert_eq!(l.cone_length, 0.0);
        }
        assert!(lamps[0].pos[0] < 0.0 && lamps[1].pos[0] > 0.0);
        assert!(mtm1_lamps(&Model::default(), "Empty").is_empty());
    }

    /// Optional regression with the player's renamed MTM1 truck pack and original MTM2 archive.
    #[test]
    fn mtm1_trucks_get_four_lamps_without_modifying_mtm2() {
        use crate::install::mount_file_as;
        let Some(path) = std::env::var_os("OMC_MTM1_TRUCK_POD") else { eprintln!("skipped: set OMC_MTM1_TRUCK_POD"); return };
        let mtm1 = || mount_file_as(std::path::Path::new(&path), "TRUCKMTM1.POD", "MTM1").unwrap();
        let mtm2 = std::env::var_os("OMC_MTM2_TRUCK_POD");
        let mut mounts = vec![mtm1()];
        if let Some(path) = &mtm2 {
            mounts.push(mount_file_as(std::path::Path::new(path), "TRUCK2.POD", "MTM2").unwrap());
        }
        let vfs = PodSet::new(mounts);
        let palettes = PaletteResolver::new(&vfs, "MTM1", None);
        for stem in ["BEARFOOT", "BIGFOOT", "BOOGEY", "CRUSHER", "GRAVE", "MONSTER",
            "OVERKILL", "POWERBIG", "RAMPAGE", "SAMSON", "SNAKEBIT", "WILDFOOT"] {
            let file = format!("{stem}MTM1.TRK");
            for id in [file.clone(), mtm1_truck_id(&file)] {
                let built = build_truck_render(&vfs, &id, &palettes).unwrap();
                let lamps = &built.render.lights;
                assert_eq!(lamps.len(), 4, "{id}: {lamps:?}");
                assert_eq!(lamps.iter().filter(|l| l.kind == 0 && l.cone_length > 0.0).count(), 2, "{id}");
                assert_eq!(lamps.iter().filter(|l| l.kind == 1).count(), 2, "{id}");
                for l in lamps {
                    assert!(l.pos[2].is_sign_positive() == (l.kind == 0), "{id}");
                    assert!(built.textures.iter().any(|t| t.name == lamp_texture_key(&l.source)), "{id}");
                    if l.kind == 0 {
                        assert_eq!(l.cone_texture, if stem == "GRAVE" { "REDFUZZ.RAW" } else { "LITEFUZZ.RAW" }, "{id}");
                        assert!(built.textures.iter().any(|t| t.name == lamp_texture_key(&l.cone_texture)), "{id}");
                    }
                }
            }
        }
        if let Some(path) = &mtm2 {
            let original = PodSet::new(vec![mount_file_as(std::path::Path::new(path), "TRUCK2.POD", "MTM2").unwrap()]);
            let a = build_truck_render(&original, "BIGFOOT.TRK", &PaletteResolver::new(&original, "MTM2", None)).unwrap();
            let b = build_truck_render(&vfs, "BIGFOOT.TRK", &PaletteResolver::new(&vfs, "MTM2", None)).unwrap();
            assert!(!a.render.lights.is_empty());
            assert_eq!(a.render.lights, b.render.lights);
        }
    }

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
