//! A replay watched from the menus, as OpenMTM2's replay screen opens one (`src/ui/screens/replay.js`, reached by
//! the Winner's Circle's Instant Replay, `ui/frame.js` `context.lastReplay`, and by Options' Instant Replay): its
//! track built in the weather and at the detail level it was raced in, with its trucks, and the replay played over a
//! session that never runs (`load::track_race` with the replay; `crate::replay` plays it). Closing it goes back to the
//! menus.

use crate::app::Race;
use crate::load::{track_race, LoadTimes, TrackRace};
use crate::track_scene::Look;
use omc_assets::pod_set::PodSet;
use omc_rules::settings::Settings;

/// The race to play `replay` over on `track` (none: the one at the path its level names), its trucks found by its vehicles. A replay of the race just run keeps its drivers'
/// names (`names`) and its surface models (`surface_boxes`, replay.js `replay.surfaceBoxes`; a .rpl file has none).
pub fn build(
    vfs: &PodSet, settings: &Settings, replay: openphotex::mtm::replay::MtmReplay, track: Option<&omc_rules::catalog::CatalogTrack>, names: Option<Vec<String>>, extension: Option<serde_json::Value>,
    surface_boxes: Option<Vec<usize>>, truck_scale: f64, conditions: Option<omc_rules::race_conditions::RaceConditions>,
) -> Result<(Race, LoadTimes), String> {
    let sit = track.map(|t| t.path.clone()).unwrap_or_else(|| omc_rules::replay::level_path(&replay.level));
    let look = if settings.look.as_str() == "classic" { Look::Classic } else { Look::Enhanced };
    let weather = replay.weather as i32;
    let detail_level = replay.detail_level;
    let visuals = omc_rules::visuals::track_visuals(settings, weather, None);
    // The saved race conditions (when present) fix the physics and rescue rules the replay's scene is built with.
    let rules = conditions.as_ref().and_then(|c| c.physics()).map(|p| p.as_str().to_string()).unwrap_or_else(|| "omtm2".into());
    let heli_response = conditions.as_ref().and_then(|c| c.heli_response()).unwrap_or(settings.heli_response);
    let t = TrackRace {
        time_of_day: Default::default(),
        heli_response,
        game_mode: None, sit: &sit, scope: track.and_then(|t| t.scope.as_deref()), weather, truck: None, replay: Some(replay), rules, difficulty: 2, look, detail_level, install: Some(crate::game_folder::game_folder(&settings.mounts)), tile_overlap: None, mode: None, visuals, effects: true, texture_size: settings.texture_size, normals: omc_rules::settings::cp4_normals_of(settings), cp3_shading: (settings.reflections, settings.cp4_normal_map_strength), waterfalls: settings.cp4_waterfalls, shadow_shells: settings.cp4_shadow_shells, veg_grass: omc_rules::options_lists::grass_level(settings) > 0, grass_level: omc_rules::options_lists::grass_level(settings), evo_life: settings.evo_life, realistic_crush: settings.realistic_crush, crush_models: true, droplets: settings.cp4_waterfall_droplets, race_line: false, original_backdrops: settings.original_backdrops, txv_ambience: omc_rules::settings::txv_ambience_of(settings), system_font: settings.system_font, surface_boxes, blimp: None, pbr: settings.pbr_materials.then(|| { let install = crate::game_folder::game_folder(&settings.mounts); crate::storage::Storage::new().load_material_packs(settings, &[], Some(&install)) }), dump_materials: None };
    let (mut race, times) = track_race(vfs, t, LoadTimes::default())?;
    if let (Some(names), Some(f)) = (names, race.replay.file.as_mut()) {
        if names.len() == f.names.len() {
            f.names = names;
        }
    }
    // The race's extension dressing, drawn again (replay.js `createExtensionScene(scene, world, replay.extension)`).
    if let Some(f) = race.replay.file.as_mut() {
        f.extension = extension.clone();
        f.truck_scale = truck_scale;
        f.conditions = conditions.clone();
    }
    race.replay.conditions = conditions;
    race.mode_dress = extension;
    race.seats = race.seats.into_iter().map(|s| s.scaled(truck_scale)).collect();
    Ok((race, times))
}
