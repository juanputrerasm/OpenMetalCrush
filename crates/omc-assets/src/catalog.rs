//! The tracks and trucks an install offers, ported from OpenMTM2 `src/worker/catalog.js` (`buildCatalog`). Like the
//! game's CRace::init (MONSTER_EXE_ANALYSIS.md section 3), every `.SIT` (`.SI2`, `.SI3`) and every `.TRK` in the
//! mounted PODs is content; WAR.SIT, GRAVEY.SIT and CHUCK.TRK are hidden. The entries are `omc_rules::catalog`'s.
//!
//! Ported: MTM2 and MTM1 tracks, CPR tracks, 4x4 Evolution tracks, the Terminal Velocity, Fury3 and Hellbender levels
//! (`tvLevels`), MTM trucks, the MTM1 trucks kept apart, and the other games' vehicles, Evolution 2's trucks listed
//! three times told apart (`variantLabels`). Not yet: a CPR track's lap length (read with the road layer; its default
//! laps take the 6000 ft of a SIT without one). 4x4 Evolution 1's Lite tracks come only through
//! the POD manager's `.LTE` add-ons, which the desktop does not offer (docs/PARITY.md, browser features).

use crate::foreign_truck::foreign_truck_id;
use crate::pod_set::PodSet;
use crate::truck::mtm1_truck_id;
use omc_rules::truck_files::{is_tr2_file, trk_twin};
use omc_rules::catalog::{variant_labels, Variant, bmp_stem, default_laps, race_type_of, Catalog, CatalogTrack, CatalogTruck, HIDDEN_TRACKS, HIDDEN_TRUCKS};
use openphotex::evo::sit::{is_evo_sit, parse_evo_sit};
use openphotex::mtm::sit::{is_mtm2_v6_situation, parse_mtm_sit, SitOrigin};
use openphotex::mtm::txv::{parse_txv_as_engine, read_txv_info, TxvLine};
use openphotex::pod::pod_path_title;
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use openphotex::truck::mtm_trk::MtmTrkDialect;
use rayon::prelude::*;

/// The world's side the SIT's coordinates are read against; the catalogue reads only its header and boxes' types.
const WORLD_FT: f64 = 8192.0;

fn dialect(d: MtmTrkDialect) -> &'static str {
    match d {
        MtmTrkDialect::Mtm1 => "MTM1",
        MtmTrkDialect::Mtm2 => "MTM2",
        MtmTrkDialect::Mtm21 => "MTM2.1",
        MtmTrkDialect::Mtm22 => "MTM2.2",
    }
}

fn stem(file: &str) -> &str {
    file.rfind('.').map(|i| &file[..i]).unwrap_or(file)
}

fn family_is_mtm(f: Option<&str>) -> bool {
    matches!(f, None | Some("MTM") | Some(""))
}

/// A `.TXV`'s keys and values in the file's order, each key once: of a key written twice the last line counts, as the
/// engine reads it (`txvPairs`).
fn txv_pairs(lines: &[TxvLine]) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for line in lines {
        let TxvLine::Key { key, value } = line else { continue };
        match pairs.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some(p) => *p = (key.clone(), value.clone()),
            None => pairs.push((key.clone(), value.clone())),
        }
    }
    pairs
}

/// `buildCatalog`.
pub fn build_catalog(vfs: &PodSet) -> Catalog {
    let mut problems = Vec::new();
    let mut tracks = Vec::new();
    // One pass over the archives in POD.INI's order, each archive's `.SIT`, `.SI2` and `.SI3` as they come.
    let order: Vec<&str> = vfs.all_mounts().map(|m| m.name.as_str()).collect();
    let mut picked: Vec<(usize, crate::pod_set::Hit)> = vfs.list(&[".SIT", ".SI2", ".SI3"]).into_iter().enumerate().collect();
    picked.sort_by_key(|(i, h)| (order.iter().position(|n| *n == h.mount.name).unwrap_or(usize::MAX), *i));
    let mtm: Vec<_> = picked.into_iter().map(|(_, h)| h).filter(|h| family_is_mtm(h.mount.family.as_deref())).collect();
    let reads: Vec<_> = mtm.par_iter().map(|h| h.mount.source.read(h.entry)).collect();
    for (hit, bytes) in mtm.iter().zip(reads) {
        let path = hit.path.clone();
        let bytes = match bytes {
            Ok(b) => b,
            Err(e) => {
                problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        let file = pod_path_title(&path);
        let sit = parse_mtm_sit(&bytes, &file, WORLD_FT);
        let game = match sit.origin {
            SitOrigin::Mtm2 => "MTM2",
            SitOrigin::Mtm1 => "MTM1",
            SitOrigin::Cpr => continue,
        };
        if !sit.lvl_name.is_empty() && vfs.find(&format!("LEVELS\\{}", pod_path_title(&sit.lvl_name))).is_none() {
            problems.push(format!("{path}: its level {} is missing", sit.lvl_name));
            continue;
        }
        let txv_path = format!("DATA\\{}.TXV", stem(&file));
        let txv = vfs.read(&txv_path).ok().flatten().map(|b| parse_txv_as_engine(&b));
        let declared = txv_pairs(txv.as_deref().unwrap_or_default());
        let txv = txv.map(|lines| read_txv_info(&lines));
        let code = sit.track_type_code.unwrap_or(-1.0);
        let race_type = race_type_of(code).to_string();
        tracks.push(CatalogTrack {
            path: path.clone(),
            pod: hit.mount.name.clone(),
            file: file.clone(),
            name: sit.track_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| file.clone()),
            locale: sit.locale_name.clone().unwrap_or_default(),
            game: game.into(),
            type_code: code,
            free_roam_only: code == 0.0,
            logo_bmp: bmp_stem(txv.as_ref().and_then(|t| t.logo.as_deref()).or(sit.logo_bmp.as_deref())),
            map_bmp: bmp_stem(sit.map_bmp.as_deref()),
            description_txt: sit.description_txt.clone(),
            ui_small: bmp_stem(txv.as_ref().and_then(|t| t.ui_small.as_deref())),
            ui_large: bmp_stem(txv.as_ref().and_then(|t| t.ui_large.as_deref())),
            race_rules: txv.as_ref().and_then(|t| t.race_rules.clone()),
            drag_par_time: sit.drag_par_time,
            sonic: sit.sonic_track,
            checkpoints: sit.boxes.iter().filter(|b| b.box_type == 6.0).count() as u32,
            weather_mask: sit.weather_mask.map(|m| m as u32),
            track_length: sit.track_length,
            default_laps: default_laps(&race_type, sit.track_length),
            race_type,
            ambient_sound: sit.ambient_sound,
            level: sit.lvl_name.clone(),
            hidden: HIDDEN_TRACKS.contains(&file.as_str()),
            format_version: is_mtm2_v6_situation(&path).then_some(6),
            txv: declared,
            ..Default::default()
        });
    }
    tracks.extend(cpr_tracks(vfs, &mut problems));
    tracks.extend(evo_tracks(vfs, &mut problems));
    tracks.extend(tv_levels(vfs, &mut problems));
    omc_rules::catalog::key_tracks(&mut tracks);

    let mut trucks = Vec::new();
    // Of a `.TRK` and a `.TR2` (the earlier form of an MTM2.2 truck, OpenMTM2 docs/DESTRUCTIBLE_TRUCKS.md) of one name,
    // only one is listed (`pair_twins`).
    let mut with_parts = std::collections::HashSet::new();
    let manifests: Vec<_> = vfs.list(&[".TRK", ".TR2"]).into_iter().filter(|h| family_is_mtm(h.mount.family.as_deref())).collect();
    let reads: Vec<_> = manifests.par_iter().map(|h| h.mount.source.read(h.entry)).collect();
    for (hit, bytes) in manifests.iter().zip(reads) {
        let Ok(bytes) = bytes else { continue };
        let file = pod_path_title(&hit.path);
        let manifest = match parse_truck_manifest(&bytes, Some(&file)) {
            Ok(m) => m,
            Err(e) => {
                problems.push(format!("{}: {e}", hit.path));
                continue;
            }
        };
        if let TruckManifest::Mtm(m) = manifest {
            if !m.parts.is_empty() {
                with_parts.insert(hit.path.to_uppercase());
            }
            trucks.push(CatalogTruck {
                path: hit.path.clone(),
                pod: hit.mount.name.clone(),
                name: if m.truck_name.is_empty() { file.clone() } else { m.truck_name.clone() },
                dialect: Some(dialect(m.dialect).into()),
                waves: m.wave_files.clone(),
                hidden: HIDDEN_TRUCKS.contains(&trk_twin(&file).as_str()),
                file,
                ..Default::default()
            });
        }
    }
    pair_twins(&mut trucks, &with_parts);
    trucks.extend(mtm1_apart_trucks(vfs));
    trucks.extend(foreign_trucks(vfs, &mut problems));
    Catalog { tracks, trucks, problems, set_aside: Vec::new() }
}

/// `cprTracks`: the CPR tracks among the mounted archives, looked up as a CPR track sees them.
fn cpr_tracks(vfs: &PodSet, problems: &mut Vec<String>) -> Vec<CatalogTrack> {
    let cpr = vfs.scoped("CPR");
    let mut out = Vec::new();
    for hit in cpr.list(&[".SIT"]) {
        if hit.mount.family.as_deref() != Some("CPR") {
            continue;
        }
        let Ok(bytes) = hit.mount.source.read(hit.entry) else { continue };
        let file = pod_path_title(&hit.path);
        let sit = parse_mtm_sit(&bytes, &file, WORLD_FT);
        if sit.origin != SitOrigin::Cpr {
            continue;
        }
        if !sit.lvl_name.is_empty() && cpr.find(&format!("LEVELS\\{}", pod_path_title(&sit.lvl_name))).is_none() {
            problems.push(format!("{}: its level {} is missing", hit.path, sit.lvl_name));
            continue;
        }
        let kind = match sit.track_type_code.map(|c| c as i64) {
            Some(4) => "Road",
            Some(5) => "Oval",
            Some(6) => "Short Oval",
            Some(7) => "Street",
            _ => "Track",
        };
        out.push(CatalogTrack {
            path: hit.path.clone(),
            pod: hit.mount.name.clone(),
            name: sit.track_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| file.clone()),
            locale: sit.locale_name.clone().unwrap_or_default(),
            game: "CPR".into(),
            scope: Some("CPR".into()),
            type_label: Some(format!("{kind} (CPR)")),
            logo_bmp: bmp_stem(sit.logo_bmp.as_deref()),
            map_bmp: bmp_stem(sit.map_bmp.as_deref()),
            type_code: sit.track_type_code.unwrap_or(0.0),
            race_type: "circuit".into(),
            default_laps: default_laps("circuit", None),
            level: sit.lvl_name.clone(),
            file,
            ..Default::default()
        });
    }
    out
}

/// `evoTracks`: the 4x4 Evolution 1 and 2 tracks, each looked up as a track of its own game. A track without
/// checkpoints (the missions) is driven in free roam only.
fn evo_tracks(vfs: &PodSet, problems: &mut Vec<String>) -> Vec<CatalogTrack> {
    let mut out = Vec::new();
    for game in ["EVO1", "EVO2"] {
        let view = vfs.scoped(game);
        for hit in view.list(&[".SIT"]) {
            if hit.mount.family.as_deref() != Some(game) {
                continue;
            }
            let Ok(bytes) = hit.mount.source.read(hit.entry) else { continue };
            if !is_evo_sit(&bytes) {
                continue;
            }
            let file = pod_path_title(&hit.path);
            let sit = match parse_evo_sit(&bytes, &file) {
                Ok(s) => s,
                Err(e) => {
                    problems.push(format!("{}: {e}", hit.path));
                    continue;
                }
            };
            let (kind, mode) = match sit.race_type as i64 {
                2 => ("Circuit".to_string(), Some("circuit")),
                3 => ("Rally".to_string(), Some("rally")),
                6 => ("Mission".to_string(), None),
                n => (format!("Type {n}"), None),
            };
            let checkpoints = sit.boxes.iter().filter(|b| b.source_class == "CCheckpoint" || b.box_type == Some(6.0)).count() as u32;
            let race_type = mode.unwrap_or("circuit").to_string();
            let length = (sit.track_length > 0.0).then_some(sit.track_length);
            out.push(CatalogTrack {
                path: hit.path.clone(),
                pod: hit.mount.name.clone(),
                name: if sit.track_name.is_empty() { file.clone() } else { sit.track_name.clone() },
                author: Some(sit.author.trim().to_string()).filter(|a| !a.is_empty()),
                checkpoints,
                game: game.into(),
                scope: Some(game.into()),
                type_label: Some(format!("{kind} ({game})")),
                free_roam_only: mode.is_none() || checkpoints == 0,
                type_code: sit.race_type,
                weather_mask: sit.weather_mask.map(|m| m as u32),
                track_length: length,
                default_laps: default_laps(&race_type, length),
                race_type,
                ambient_sound: sit.ambient_sound,
                level: sit.lvl_name.clone(),
                file,
                ..Default::default()
            });
        }
    }
    out
}

/// The games whose levels are listed as places to drive or fly about in, and how each is titled (`TV_LEVEL_GAMES`).
pub const TV_LEVEL_GAMES: [(&str, &str); 2] = [("TV", "TV/F3"), ("HB", "HB")];

/// `tvLevels`: the Terminal Velocity, Fury3 and Hellbender levels among the mounted archives (`crate::tv_track`): the
/// surface levels, each named by its `LEVELS\<level>.LVL`. They have no race: free roam and fly-by only, and no
/// tournament takes them. A Terminal Velocity level and a Fury3 one cannot be told apart by their files, so both are
/// "TV/F3".
fn tv_levels(vfs: &PodSet, problems: &mut Vec<String>) -> Vec<CatalogTrack> {
    let mut out = Vec::new();
    for (game, label) in TV_LEVEL_GAMES {
        let view = vfs.scoped(game);
        let mut seen = std::collections::HashSet::new();
        for hit in view.list(&[".LVL"]) {
            let file = pod_path_title(&hit.path).to_uppercase();
            let p = hit.path.to_uppercase();
            if hit.mount.family.as_deref() != Some(game) || seen.contains(&file) || !(p.starts_with("LEVELS\\") || p.starts_with("LEVELS/")) {
                continue;
            }
            seen.insert(file.clone());
            let bytes = match hit.mount.source.read(hit.entry) {
                Ok(b) => b,
                Err(e) => {
                    problems.push(format!("{}: {e}", hit.path));
                    continue;
                }
            };
            let Some(lvl) = crate::tv_track::drivable_tv_level(&bytes) else { continue };
            if (lvl.origin == openphotex::tv::lvl::TvLvlOrigin::Hb) != (game == "HB") {
                continue;
            }
            out.push(CatalogTrack {
                path: hit.path.clone(),
                pod: hit.mount.name.clone(),
                name: lvl.display_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| file.trim_end_matches(".LVL").to_string()),
                game: game.into(),
                scope: Some(game.into()),
                type_label: Some(format!("Level ({label})")),
                free_roam_only: true,
                no_tournament: true,
                type_code: 0.0,
                race_type: "freeroam".into(),
                default_laps: 1,
                level: file.clone(),
                file,
                ..Default::default()
            });
        }
    }
    out
}

/// One truck of a `.TR2` and the `.TRK` beside it: the `.TRK` if it has parts itself (`with_parts`, paths in upper case),
/// otherwise the `.TR2`, marked `twin`. Those that read, so a `.TR2` that does not leaves its `.TRK` listed.
fn pair_twins(trucks: &mut Vec<CatalogTruck>, with_parts: &std::collections::HashSet<String>) {
    let paths: std::collections::HashSet<String> = trucks.iter().map(|t| t.path.to_uppercase()).collect();
    let mut dropped = std::collections::HashSet::new();
    for t in trucks.iter_mut().filter(|t| is_tr2_file(&t.path)) {
        let twin = trk_twin(&t.path).to_uppercase();
        if with_parts.contains(&twin) {
            dropped.insert(t.path.to_uppercase());
        } else {
            t.twin = paths.contains(&twin);
            dropped.insert(twin);
        }
    }
    trucks.retain(|t| !dropped.contains(&t.path.to_uppercase()));
}

/// `mtm1ApartTrucks`: MTM1 trucks an MTM2 truck of the same file name shadows, as `MTM1:<file>`, marked `apart`.
fn mtm1_apart_trucks(vfs: &PodSet) -> Vec<CatalogTruck> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for mount in vfs.all_mounts() {
        if !family_is_mtm(mount.family.as_deref()) {
            continue;
        }
        for entry in &mount.archive.entries {
            let p = entry.normalized_name.replace('\\', "/");
            let Some(rest) = p.strip_prefix("TRUCK/") else { continue };
            if rest.contains('/') || !rest.ends_with(".TRK") {
                continue;
            }
            let file = pod_path_title(&p).to_uppercase();
            if seen.contains(&file) || vfs.find(&entry.normalized_name).is_some_and(|h| std::ptr::eq(h.mount, mount)) {
                continue;
            }
            seen.insert(file.clone());
            let Ok(bytes) = mount.source.read(entry) else { continue };
            if let Ok(TruckManifest::Mtm(m)) = parse_truck_manifest(&bytes, Some(&file)) {
                if m.dialect != MtmTrkDialect::Mtm1 {
                    continue;
                }
                out.push(CatalogTruck {
                    path: entry.normalized_name.clone(),
                    pod: mount.name.clone(),
                    file: mtm1_truck_id(&file),
                    name: format!("{} (MTM1)", if m.truck_name.is_empty() { &file } else { &m.truck_name }),
                    dialect: Some("MTM1".into()),
                    game: Some("MTM1".into()),
                    apart: true,
                    waves: m.wave_files.clone(),
                    hidden: HIDDEN_TRUCKS.contains(&file.as_str()),
                    twin: false,
                });
            }
        }
    }
    out
}

/// `foreignTrucks`: CPR's cars and the 4x4 Evolution trucks, after MTM's own, as `<GAME>:<file>`.
fn foreign_trucks(vfs: &PodSet, problems: &mut Vec<String>) -> Vec<CatalogTruck> {
    let mut out = Vec::new();
    let mut variants: Vec<(usize, Variant)> = Vec::new();
    for (game, folder, ext) in [("CPR", "VEHICLE", ".CAR"), ("EVO1", "TRUCK", ".TRK"), ("EVO2", "TRUCK", ".TRK")] {
        let view = vfs.scoped(game);
        let mut seen = std::collections::HashSet::new();
        for hit in view.list(&[ext]) {
            let p = hit.path.to_uppercase().replace('/', "\\");
            if hit.mount.family.as_deref() != Some(game) || !p.starts_with(&format!("{folder}\\")) {
                continue;
            }
            let file = pod_path_title(&hit.path).to_uppercase();
            if !seen.insert(file.clone()) {
                continue;
            }
            let bytes = match hit.mount.source.read(hit.entry) {
                Ok(b) => b,
                Err(e) => {
                    problems.push(format!("{}: {e}", hit.path));
                    continue;
                }
            };
            let (name, quick_class, parts, displacement) = match (game, parse_truck_manifest(&bytes, Some(&file))) {
                ("CPR", Ok(TruckManifest::CprCar(c))) => (c.truck_name, 0.0, 0, 0.0),
                (_, Ok(TruckManifest::Evo(e))) if game != "CPR" => {
                    let spec = |k: &str| e.specs.0.iter().find(|(key, _)| key == k).map(|(_, v)| spec_number(v)).filter(|n| n.is_finite()).unwrap_or(0.0);
                    (e.truck_name.clone(), spec("truckQuickClass"), e.stock_parts.len(), spec("eng.displacement"))
                }
                _ => continue,
            };
            let base = if name.is_empty() { file.clone() } else { name.clone() };
            variants.push((out.len(), Variant { base, file: file.clone(), quick_class, parts, displacement }));
            out.push(CatalogTruck {
                path: hit.path.clone(),
                pod: hit.mount.name.clone(),
                file: foreign_truck_id(game, &file),
                name: format!("{} ({game})", if name.is_empty() { &file } else { &name }),
                dialect: Some(game.into()),
                game: Some(game.into()),
                ..Default::default()
            });
        }
    }
    // Vehicles of one game that share a name are told apart (`variantLabels`).
    for (i, v) in &variants {
        let game = out[*i].game.clone().unwrap_or_default();
        let group: Vec<&(usize, Variant)> = variants.iter().filter(|(j, w)| out[*j].game.as_deref() == Some(game.as_str()) && w.base == v.base).collect();
        let labels = variant_labels(&group.iter().map(|g| g.1.clone()).collect::<Vec<_>>());
        if let Some(k) = group.iter().position(|g| g.0 == *i) {
            out[*i].name = format!("{} ({game})", labels[k]);
        }
    }
    out
}

/// `Number(spec)`: a number, the number a text says, or a tuple's `join(",")` (one number only).
fn spec_number(v: &openphotex::evo::trk::EvoTrkSpec) -> f64 {
    use openphotex::evo::trk::EvoTrkSpec;
    match v {
        EvoTrkSpec::Number(n) => *n,
        EvoTrkSpec::Text(t) => t.trim().parse().unwrap_or(f64::NAN),
        EvoTrkSpec::Numbers(n) if n.len() == 1 => n[0],
        EvoTrkSpec::Numbers(n) if n.is_empty() => 0.0,
        EvoTrkSpec::Numbers(_) => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::mount_install;
    use std::path::PathBuf;

    fn install() -> Option<PathBuf> {
        let root = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let p = root.join("mtm2");
        p.join("POD.INI").exists().then_some(p)
    }

    // OpenMTM2 tests/vfs-catalog.test.mjs: the stock tracks and trucks are listed, Torture Pit hidden.
    #[test]
    fn the_stock_install_lists_its_tracks_and_trucks() {
        let Some(folder) = install() else { return };
        let i = mount_install(&folder).unwrap();
        let c = build_catalog(&i.pods);
        let tpark = c.track("TPARK.SIT").expect("TPARK.SIT");
        assert_eq!(tpark.race_type, "circuit");
        assert!(tpark.default_laps >= 1);
        assert!(c.tracks.iter().any(|t| t.file == "WAR.SIT" && t.hidden));
        assert!(c.trucks.iter().any(|t| t.file == "BIGFOOT.TRK" && !t.hidden));
    }
}
