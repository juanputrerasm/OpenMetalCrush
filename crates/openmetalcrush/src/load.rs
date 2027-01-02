//! A race from the game's files, as OpenMTM2's race screen starts one (`src/ui/screens/race.js`: the worker's track
//! build, then the session's init payload, around its line 849): the install mounted in place through its `POD.INI`
//! (an add-on POD first, as the POD manager adds one), the track built (omc-assets), the session made, and the build's
//! picture turned into the renderer's scene (`track_scene`). Nothing is copied or cached on disk.

use crate::app::Race;
use crate::cli::Args;
use crate::track_scene::{adapt_with_pbr, Look, PbrAdapt};
use omc_assets::install::{find_case_insensitive, mount_file, mount_install};
use omc_assets::pod_set::PodSet;
use omc_assets::session::{session_init, InitOptions};
use omc_assets::track::{build_track, BuildOptions};
use omc_rules::cameras::Straight;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The MTM2 install (`game_folder`): `--install`, Options' folder, the executable's folder, or the development one.
fn install_folder() -> PathBuf {
    crate::game_folder::game_folder(&crate::storage::Storage::new().load_settings().mounts)
}

/// A track's SIT as the archives name it: "TPARK", "TPARK.SIT" or "WORLD\TPARK.SIT".
fn sit_path(name: &str) -> String {
    let n = name.replace('/', "\\");
    let n = if n.contains('\\') { n } else { format!("WORLD\\{n}") };
    let file = n.rsplit('\\').next().unwrap_or("");
    if file.contains('.') { n } else { format!("{n}.SIT") }
}

/// The milliseconds each loading stage took, for the log and the bench report.
#[derive(Debug, Clone, Default)]
pub struct LoadTimes {
    pub stages: Vec<(&'static str, f64)>,
}

impl LoadTimes {
    fn lap(&mut self, stage: &'static str, since: &mut Instant) {
        let now = Instant::now();
        self.stages.push((stage, (now - *since).as_secs_f64() * 1e3));
        *since = now;
    }
}

pub fn race(args: &Args) -> Result<(Race, LoadTimes), String> {
    let mut times = LoadTimes::default();
    let mut clock = Instant::now();
    let folder = install_folder();
    let install = mount_install(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for w in &install.warnings {
        eprintln!("{w}");
    }
    // The add-ons first, then the install's archives in POD.INI order (OpenMTM2's POD manager).
    let mut addon_sit = None;
    let vfs = if args.pods.is_empty() {
        install.pods
    } else {
        let mut mounts = Vec::new();
        for pod in &args.pods {
            let path = Path::new(pod);
            // A game folder (4x4 Evolution, CART Precision Racing...): its archives as OpenMTM2's POD manager adds one
            // (worker/addon-store.js `addGameFolder`), of the game its archives are.
            if path.is_dir() {
                let pods = std::fs::read_dir(path).map_err(|e| format!("{pod}: {e}"))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pod")));
                let game = pods.filter_map(|p| omc_assets::addons::file_game(&p)).find(|g| g != "MTM2").unwrap_or_else(|| "MTM2".into());
                mounts.extend(omc_assets::install::mount_game_folder(path, &game).unwrap_or_default());
                continue;
            }
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let m = mount_file(path, &name).map_err(|e| format!("{pod}: {e}"))?;
            if addon_sit.is_none() {
                addon_sit = m.archive.entries.iter().map(|e| e.name.clone()).find(|n| {
                    let u = n.to_uppercase();
                    u.starts_with("WORLD\\") && !u[6..].contains('\\') && [".SIT", ".SI2", ".SI3"].iter().any(|x| u.ends_with(x))
                });
            }
            mounts.push(m);
        }
        for key in &install.ini.keys {
            if let Some(path) = find_case_insensitive(&install.folder, key) {
                if let Ok(m) = mount_file(&path, key) {
                    mounts.push(m);
                }
            }
        }
        PodSet::new(mounts)
    };
    times.lap("mount", &mut clock);

    // A saved replay to play (`--replay`): its track, weather and trucks (replay.js `levelPath`), and its saved
    // race conditions when it has them.
    let (replay_file, replay_conditions) = match &args.replay {
        Some(p) => {
            let (replay, conditions) = crate::replay::load_rpl_file(Path::new(p))?;
            (Some(replay), conditions)
        }
        None => (None, None),
    };
    let sit = match (replay_file.as_ref().map(|r| omc_rules::replay::level_path(&r.level)).or(args.track.clone()).as_ref(), addon_sit) {
        (Some(t), _) => sit_path(t),
        (None, Some(s)) => s,
        (None, None) => return Err(format!("Name a track (--track TPARK.SIT), or an add-on POD with one level.\n\n{}", crate::cli::USAGE)),
    };
    // An extension mode locks its weather (`extension.weather`: Hockey's Snow), as the menus' race does.
    let locked = args.game_mode.as_deref().and_then(omc_rules::extensions::extension_by_id).and_then(|m| m.weather).map(|w| w as i32);
    let weather = replay_file.as_ref().map(|r| r.weather as i32).or(locked).or(args.weather).unwrap_or(0);
    let look = if args.look.as_deref() == Some("classic") { Look::Classic } else { Look::Enhanced };
    // What the track is built with for the port's scenery (race.js `trackVisuals`): the stored settings under this run's
    // preset. The track is built before the window opens: Auto picks by the graphics card's name, asked of the adapter
    // the renderer will take, and by the picture's size where the run gives one (app.rs `attach` picks again with the
    // window's screen).
    let mut settings = crate::storage::Storage::new().load_settings();
    args.override_graphics(&mut settings);
    let hardware = omc_rules::graphics::Hardware {
        renderer: omc_render::gpu_name().unwrap_or_default(),
        device_memory: None,
        pixels: args.size.map(|(w, h)| w as f64 * h as f64),
    };
    omc_rules::graphics::apply_graphics(&mut settings, &hardware);
    settings.rain_puddles |= args.puddles;
    let visuals = omc_rules::visuals::track_visuals(&settings, weather, None);
    let extra_packs: Vec<PathBuf> = args.material_packs.iter().map(PathBuf::from).collect();
    let pbr = if settings.pbr_materials || args.dump_materials.is_some() {
        Some(crate::storage::Storage::new().load_material_packs(&settings, &extra_packs, Some(&folder)))
    } else {
        None
    };
    let dump_materials = args.dump_materials.as_ref().map(PathBuf::from);
    let pbr_active = settings.pbr_materials;
    // A replay builds with its recorded detail level (`replay.js`: `replay.detailLevel ?? settings.detailLevel`).
    let detail_level = replay_file.as_ref().map(|r| r.detail_level).unwrap_or_else(|| {
        let extension = args.game_mode.as_deref().and_then(omc_rules::extensions::extension_by_id);
        extension.and_then(|m| m.detail_level).map(|d| d as f64).unwrap_or(settings.detail_level as f64)
    });
    let o = TrackRace { time_of_day: Default::default(), heli_response: settings.heli_response, sit: &sit, scope: None, weather, truck: args.truck.as_deref(), replay: replay_file, rules: args.rules.clone().unwrap_or_else(|| "omtm2".into()), difficulty: args.difficulty.unwrap_or(2), look, detail_level, install: Some(folder), tile_overlap: None, mode: args.mode.clone(), game_mode: args.game_mode.as_deref().and_then(omc_rules::extensions::extension_by_id).filter(|m| omc_rules::extensions::is_ported(m.id)).map(|m| (m, omc_rules::extension_settings::settings_for_extension(&settings.extensions, m.id))), visuals, effects: true, texture_size: settings.texture_size, normals: omc_rules::settings::cp4_normals_of(&settings), cp3_shading: (settings.reflections, settings.cp4_normal_map_strength), waterfalls: settings.cp4_waterfalls, shadow_shells: settings.cp4_shadow_shells, realistic_crush: settings.realistic_crush, crush_models: true, veg_grass: omc_rules::options_lists::grass_level(&settings) > 0, grass_level: omc_rules::options_lists::grass_level(&settings), evo_life: settings.evo_life, droplets: settings.cp4_waterfall_droplets, race_line: settings.race_line, original_backdrops: settings.original_backdrops, txv_ambience: omc_rules::settings::txv_ambience_of(&settings), system_font: settings.system_font, surface_boxes: None, blimp: settings.mtm2_blimp.then_some(settings.detail_level), pbr: pbr_active.then_some(pbr.clone()).flatten(), dump_materials: dump_materials.zip(pbr) };
    let (mut race, times) = track_race(&vfs, o, times)?;
    if let Some(conditions) = replay_conditions.clone() {
        race.replay.conditions = Some(conditions.clone());
        if let Some(f) = race.replay.file.as_mut() {
            f.conditions = Some(conditions);
        }
    }
    Ok((race, times))
}

/// A track raced (or a replay played) without the menus' entrants: the SIT's grid, the player's truck in slot 0.
pub struct TrackRace<'a> {
    pub sit: &'a str,
    /// The track's lookup family (the catalogue's `scope`), for one of another game than MTM.
    pub scope: Option<&'a str>,
    pub weather: i32,
    pub time_of_day: omc_rules::weather::TimeOfDay,
    pub truck: Option<&'a str>,
    pub replay: Option<openphotex::mtm::replay::MtmReplay>,
    /// The replay's surface models (a race's own film, replay.js `replay.surfaceBoxes`; a .rpl file carries none).
    pub surface_boxes: Option<Vec<usize>>,
    /// The detail level the blimp is judged by where Options let it fly (`Settings::mtm2_blimp`); None: no blimp (a
    /// fly-by, a replay).
    pub blimp: Option<u32>,
    pub rules: String,
    pub heli_response: omc_rules::settings::HeliResponse,
    pub difficulty: i32,
    pub look: Look,
    /// Scenery detail level: boxes above its priority are not drawn and may not collide (`detailLevel`). A replay uses
    /// its recorded level (`replay.detail_level`), not the current Options choice.
    pub detail_level: f64,
    pub install: Option<PathBuf>,
    /// The ground tiles' overlap (the console's `overlap`); None: the track's own.
    pub tile_overlap: Option<bool>,
    /// The race's mode ("circuit", "drag", ...: `--mode`); None: a circuit.
    pub mode: Option<String>,
    /// An extension mode (`--game-mode`, a dev check): its payload made as the race screen makes it, by the stored
    /// settings, with no picks.
    pub game_mode: Option<(&'static omc_rules::extensions::Manifest, serde_json::Map<String, serde_json::Value>)>,
    /// What the track is built with for the port's scenery (game/visuals.js `trackVisuals`).
    pub visuals: omc_rules::visuals::TrackVisuals,
    /// What the effects read of the track is made (`race_effects::prepare`): not for a fly-by.
    pub effects: bool,
    /// The Texture size limit the HD ground tiles are kept to (settings `textureSize`, track-build.js `hdTextureLimit`).
    pub texture_size: u32,
    /// Community Patch 4's Normal-Terrain and Normal-Water switches (omc-render's water reads Normal-Water's).
    pub normals: omc_rules::settings::Cp4Normals,
    /// Options' Reflections (`reflections`: the sky Community Patch 3's reflective materials mirror) and Community Patch
    /// 4's model normal map strength in percent (`cp4NormalMapStrength`): track_scene.rs `adapt_with`.
    pub cp3_shading: (bool, f64),
    /// Options' "Waterfalls" (`cp4Waterfalls`).
    pub waterfalls: bool,
    /// Options' "Roofed arenas lit as outdoors" (`cp4ShadowShells`, render/sun-shadows.js `enableSunShadows`).
    pub shadow_shells: bool,
    /// Top-crush cars that dent (race.js `createTrackWorld`'s `crushedCars`).
    pub realistic_crush: bool,
    /// The vehicles that crush by their model's record have models of their own (`crushModels`): not in the fly-by.
    pub crush_models: bool,
    /// Community Patch 4's grass (the Grass slider is not None, render/track-scene.js `grass`).
    pub veg_grass: bool,
    /// The Evo grass slider's level (`grassLevel`) and Options' "Evo AI life" (4x4 Evolution tracks).
    pub grass_level: u32,
    pub evo_life: bool,
    /// Options' "Waterfall droplets" (`cp4WaterfallDroplets`).
    pub droplets: bool,
    /// Options' "Racing line" (`raceLine`; render/race-line.js), none in a replay.
    pub race_line: bool,
    /// Options' "Original backdrops" (`originalBackdrops`; worker/track-build.js `originalBackdrop`).
    pub original_backdrops: bool,
    /// Which parts of the track's own ambience are used (`omc_rules::settings::txv_ambience_of`).
    pub txv_ambience: omc_rules::ambience::AmbienceParts,
    /// Options' "OpenMTM2 font in-game" (`systemFont`): the HUD's fonts in OpenMTM2's own.
    pub system_font: bool,
    /// Physically based material layer packs (`pbrMaterials`, docs/PBR_MATERIALS.md), None when PBR is off.
    pub pbr: Option<omc_assets::materials::MaterialPackSet>,
    /// Optional `--dump-materials <path>`: writes a clean-room starter pack manifest for the loaded track.
    pub dump_materials: Option<(PathBuf, omc_assets::materials::MaterialPackSet)>,
}

/// `race`'s build once the archives are mounted (also a replay from the menus, `replay_race`).
pub fn track_race(vfs: &PodSet, mut t: TrackRace, mut times: LoadTimes) -> Result<(Race, LoadTimes), String> {
    let mut clock = Instant::now();
    // The material packs in the mounted PODs (MATERIALS.POD, the stock trucks' and tracks' packs) with those on disk.
    for packs in [t.pbr.as_mut(), t.dump_materials.as_mut().map(|(_, p)| p)].into_iter().flatten() {
        packs.add_pod_packs(vfs);
        for w in &packs.warnings {
            eprintln!("materials: {w}");
        }
    }
    if let Some(packs) = &t.pbr {
        let in_pods = packs.packs.iter().filter(|p| p.root.starts_with("<pod>")).count();
        eprintln!("materials: {} packs, {in_pods} of them from the mounted PODs", packs.packs.len());
    }
    let sit = t.sit.to_string();
    let home = omc_assets::track::scoped_view(vfs, t.scope);
    let weather = t.weather;
    let replay_file = t.replay;
    let replay_surfaces = t.surface_boxes.clone();
    let fallback = "BIGFOOT.TRK".to_string();
    let mut truck_files = vec![fallback.clone()];
    if let Some(tr) = t.truck {
        truck_files.push(tr.to_string());
    }
    truck_files.extend(replay_file.iter().flat_map(|r| r.vehicles.iter().map(|v| v.truck.clone())));
    let race_type = t.mode.clone().unwrap_or_else(|| "circuit".into());
    let race_line_mode = race_type.clone();
    let detail_level = t.detail_level;
    let mut build = build_track(&home, &sit, &BuildOptions { truck_files, weather, time_of_day: t.time_of_day, tile_overlap: t.tile_overlap, race_type: race_type.clone(), detail_level, visuals: t.visuals, hd_texture_limit: t.texture_size as usize, smooth_tiles: t.look == Look::Enhanced, waterfalls: t.waterfalls, veg_grass: t.veg_grass, original_backdrops: t.original_backdrops, txv_ambience: t.txv_ambience, ..Default::default() }).map_err(|e| format!("{sit}: {e}"))?;
    // Community Patch 4's 3D cockpits (worker/cockpit3d.js), shown where a mounted archive has them.
    omc_assets::cockpit3d::add_truck_cockpits(vfs, &mut build.render, &omc_assets::palette::PaletteResolver::new(vfs, "MTM2", None));
    if !build.problems.is_empty() {
        eprintln!("{sit}: {} missing files ({})", build.problems.len(), build.problems.iter().take(6).cloned().collect::<Vec<_>>().join(", "));
    }
    for (stage, ms) in &build.timings {
        times.stages.push((stage, *ms));
    }
    times.lap("build", &mut clock);

    let rules = t.rules.clone();
    let difficulty = t.difficulty;
    let o = InitOptions { weather, fallback_truck: fallback.clone(), mode: race_type, ..Default::default() };
    let mut init = session_init(&build, &rules, difficulty, &o)?;
    init.heli_response = t.heli_response;
    if init.trucks.is_empty() {
        return Err(format!("{sit} has no start grid."));
    }
    // What the mode draws (`extensionDress`), for the dev check's race.
    let mut dress: Option<serde_json::Value> = None;
    init.truck_scale = t.game_mode.as_ref().map(|(m, _)| m.truck_scale);
    if let Some((m, own)) = &t.game_mode {
        let ctx = omc_rules::extensions::race_loader::PrepareCtx { entrants: init.trucks.len(), length: omc_rules::extensions::extension_length(&serde_json::Map::new(), Some(m)).unwrap_or(3), settings: own, picks: None };
        let mut draw = omc_sim::extensions::party_common::PartyRandom::of_payload(&serde_json::Value::Null);
        // Deathmatch's spawn spots on the spawn ground (game/spawn-ground.js), each truck by its own grid slot.
        let deathmatch = (m.id == "deathmatch").then(|| {
            let ground = crate::combat_layout::spawn_ground(&build);
            let slots: Vec<usize> = (0..init.trucks.len()).collect();
            crate::combat_layout::prepare_deathmatch_race(m, &ctx, &build, &mut init, ground.as_ref(), &slots, &race_type_of(&t.mode), build.sim.grid.len())
        });
        let prepared = match deathmatch {
            Some(x) => Some(x),
            None => crate::party_layout::prepare(m, &ctx, &build, &mut init, &mut || draw.next())?,
        };
        if let Some(x) = prepared {
            init.extension = Some(x.simulation);
            dress = Some(x.dress);
        }
        // A mode driven alone takes no opponents (`opponentsFor`), and one that does not keep the track's race brings
        // its own (race.js).
        if omc_rules::extensions::solo_extension(Some(m)) {
            init.trucks.truncate(1);
        }
        if !m.keeps_race {
            crate::race_mode::own_race(&mut init);
        }
        if let (Some(laps), Some(r)) = (m.fixed_laps, init.race.as_mut()) {
            r.laps = Some(laps as f64);
        }
    }
    // A dev check (not stored): `OMC_LOOSE_WHEELS=<repair seconds>` rides Wheels damage on a `--track` race, as
    // Options' Wheels damage does on the menus' (`looseWheelsFor`).
    if let Some(repair_s) = std::env::var("OMC_LOOSE_WHEELS").ok().and_then(|v| v.parse::<f64>().ok()) {
        init.loose_wheels = omc_sim::init::LooseWheels(Some(serde_json::json!({ "mode": "loose-wheels", "repairS": repair_s })));
    }
    // Which built truck each slot drives (as session_init picks: the SIT's, else the fallback).
    let render_index = |file: &str| build.render.trucks.iter().position(|t| t.file.eq_ignore_ascii_case(file));
    let fallback_index = render_index(&fallback).or(if build.render.trucks.is_empty() { None } else { Some(0) });
    let mut slot_models: Vec<usize> = build
        .sim
        .grid
        .iter()
        .take(init.trucks.len())
        .map(|g| if build.sim.truck(&g.file).is_some() { render_index(&g.file) } else { None }.or(fallback_index).unwrap_or(0))
        .collect();
    slot_models.resize(init.trucks.len(), fallback_index.unwrap_or(0));
    // The player's own truck in slot 0 (race.js: the Garage's choice), its figures from an init made with it.
    if let Some(tr) = t.truck {
        let mine = InitOptions { vehicles: Some(vec![tr.to_string()]), ..o.clone() };
        let with = session_init(&build, &rules, difficulty, &mine)?;
        if let (Some(i), Some(w)) = (render_index(&omc_assets::truck::truck_key(tr)), with.trucks.first()) {
            init.trucks[0].truck = w.truck.clone();
            slot_models[0] = i;
        } else {
            eprintln!("{tr}: not built; the player drives {}", build.render.trucks.get(slot_models[0]).map(|t| t.file.as_str()).unwrap_or("?"));
        }
    }
    // The player drives (the init's reference races give every truck to the computer drivers); `--autopilot` hands it
    // back once the session runs, as GOLD's autopilot does.
    init.trucks[0].autopilot = false;
    let straights: Vec<Straight> = init.course.as_ref().map(|c| c.iter().map(|s| Straight { start_ft: s.start_ft, end_ft: s.end_ft }).collect()).unwrap_or_default();
    let line_straights = crate::track_scene::line_straights(init.course.as_deref());
    let checkpoints = init.race.as_ref().map(|r| r.checkpoints.len()).unwrap_or(0);
    let terrain = crate::debug_scene::terrain_of(&init);
    times.lap("session init", &mut clock);
    let hud_course = crate::race_hud::map_course(&build.sim.course, init.course.as_deref());
    let summit_race = init.race.as_ref().and_then(|r| r.mode.as_deref()) == Some("summit");
    let session = omc_sim::Session::new(init).map_err(|e| format!("{sit}: {e}"))?;
    // The models the session registered as CP4 surface boxes and their mesh (race.js `surfaceBoxes`,
    // `surfaceModelsFromBuild`; CP4 beta 0.54 hotfix 4); a replay's are its own (replay.js `replay.surfaceBoxes`).
    let surface_boxes = if replay_file.is_some() { replay_surfaces.clone().unwrap_or_default() } else { [session.surface_box_sources(), session.loop_box_sources()].concat() };
    // The flat boxes that make loops are in the same list, told apart by having no model (CP4 beta 0.56).
    let loop_plates = std::sync::Arc::new(omc_assets::surface_models::loop_plates_from_build(&build.sim.boxes, &surface_boxes));
    let surface_models = omc_assets::surface_models::surface_models_from_build(&build.sim.boxes, &build.sim.collision_soups, &surface_boxes, session.world.world_ft)
        .map(std::sync::Arc::new);
    times.lap("session", &mut clock);

    let look = t.look;
    if let Some((path, packs)) = &t.dump_materials {
        let template = omc_assets::materials::dump_track_material_template(&sit, &build.render, &packs.stack);
        match serde_json::to_string_pretty(&template) {
            Ok(json) => {
                if let Err(e) = std::fs::write(path, format!("{json}\n")) {
                    eprintln!("materials: failed to write {}: {e}", path.display());
                } else {
                    eprintln!("materials: wrote starter manifest ({} rules) to {}", template.rules.len(), path.display());
                }
            }
            Err(e) => eprintln!("materials: failed to serialize template: {e}"),
        }
    }
    // The sky is kept in every weather: the renderer hides it where the weather shows fog alone, and with "Volumetric
    // weather" draws it veiled in every weather (weather-scene.js `skyShown`).
    let pbr_adapt = t.pbr.as_ref().map(|packs| PbrAdapt { packs, track: Some(&sit) });
    let mut adapted = adapt_with_pbr(&build.render, look, true, t.cp3_shading.0, t.cp3_shading.1, pbr_adapt.as_ref());
    // MTM2's blimp on a Circuit or a Rally at detail 2 or more (race.js `hasBlimp`).
    let blimp = adapted.scene.blimp.is_some() && t.blimp.is_some_and(|d| omc_rules::blimp::has_blimp(d, &race_line_mode));
    if !blimp {
        adapted.scene.blimp = None;
    }
    if !t.shadow_shells {
        adapted.scene.shadow_shells.clear();
    }
    let crushed = if t.crush_models { crate::crushed_cars::split_crush_cars(&build.render, &mut adapted.scene, session.world.world_ft, t.realistic_crush) } else { None };
    // The ground in the weather begins in the race's (render/ground-surface.js `set` at the start).
    adapted.scene.ground_weather.weather = weather;
    crate::track_scene::prop_snow(&build.render, &mut adapted.scene);
    crate::track_scene::move_tile_stacks(&mut build.render.terrain.atlas.stacks, &mut adapted.scene);
    adapted.scene.weather = crate::weather_art::weather_art(vfs, &build.render, look == Look::Enhanced);
    // The land in "Reflective water" takes each cell's colour from the texture it wears (omc-render water_land.rs).
    if let Some(w) = adapted.scene.water.as_mut() {
        w.land_tones = crate::track_scene::land_tones(&build.render, &build.sim.clr);
        w.detail = crate::track_scene::water_detail(&build.render, &t.normals);
    }
    // Community Patch 4's waterfalls only while Options' "Waterfalls" is on (the engine's `[Graphics] waterfalls`).
    if !t.waterfalls {
        if let Some(w) = adapted.scene.water.as_mut() {
            w.falls = None;
        }
    }
    // Their droplets with Options' "Waterfall droplets" (cp4-falls.js `droplets`).
    if let (true, Some(fs), Some(m)) = (t.droplets, adapted.scene.water.as_mut().and_then(|w| w.falls.as_mut()), build.render.falls.as_ref()) {
        fs.droplets = m.falls.clone();
    }
    // MTM2's truck reflections in the race's weather (Options, Advanced; render/truck-reflection.js).
    adapted.scene.truck_env = crate::track_scene::truck_env(vfs, omc_rules::weather::lighting_preset(t.time_of_day.scene(weather)));
    // 4x4 Evolution's grass by the Evo grass slider and AI life's birds by Options' "Evo AI life".
    let evo = crate::evo_scenery::prepare((&mut build.render.evo_grass, &mut build.render.evo_life, build.render.water_level_ft, &build.render.objects), &mut adapted.scene, t.grass_level, t.evo_life, look == Look::Enhanced);
    // With Smooth terrain the ground drawn is not quite the ground driven on (race.js `relief`): made once, here.
    let ground = crate::race_ground::RaceGround::from_build(&build.render, &build.sim).map(std::sync::Arc::new);
    let truck_scale = omc_rules::extensions::extension_truck_scale(t.game_mode.as_ref().map(|(m, _)| *m));
    let seats: Vec<_> = crate::race_ground::seats(&build.render, &build.sim).into_iter().map(|s| s.scaled(truck_scale)).collect();
    let ground_at = |x: f64, z: f64| match &ground {
        Some(g) => g.ground_at(x, z),
        None => terrain.as_ref().map(|t| openphotex_sim::mtm2::terrain_height_at(t, x, z)).unwrap_or(0.0),
    };
    // Community Patch 3's racing line (race.js `createRaceLine`), on the surface models as CP4 beta 0.54 hotfix 4 lays
    // it, else on the drawn ground (`createLineHeights(ground, surfaceSight)`).
    let sight = surface_models.as_deref().map(|m| move |a: [f64; 3], b: [f64; 3]| m.segment_hit(&a, &b));
    let mut heights = omc_rules::surface_models::LineHeights::new(&ground_at, sight.as_ref().map(|f| f as omc_rules::cameras::BlockedFn)).on_boxes(crate::track_scene::line_ground(&build.sim));
    adapted.scene.lines.extend(crate::track_scene::race_line(t.race_line, &race_line_mode, &line_straights, &mut |x, z, c, d| heights.sample(x, z, c, d)));
    if t.mode.as_deref() == Some("drag") {
        // On the drawn ground (race.js `createDragBeams(..., ground)`).
        adapted.scene.drag_beams = crate::track_scene::drag_beams_mesh(&build.sim.checkpoints, &ground_at);
        adapted.looks.drag_beams = adapted.scene.drag_beams.is_some();
    }
    times.lap("scene", &mut clock);
    let names = slot_models
        .iter()
        .enumerate()
        .map(|(i, &m)| {
            let n = build.render.trucks.get(m).map(|t| t.name.clone()).unwrap_or_default();
            if i == 0 { format!("You ({n})") } else if n.is_empty() { format!("Truck {}", i + 1) } else { n }
        })
        .collect();
    let world_ft = session.world.world_ft;
    let names: Vec<String> = names;
    let entrants: Vec<(String, String)> = slot_models.iter().zip(&names).map(|(&m, n)| (build.render.trucks.get(m).map(|t| t.file.clone()).unwrap_or_default(), n.clone())).collect();
    let (replay_slot_models, replay_truck_names) = match replay_file.as_ref() {
        Some(r) => {
            let (models, names) = replay_trucks(&r.vehicles, &build.render.trucks, fallback_index.unwrap_or(0));
            (Some(models), Some(names))
        }
        None => (None, None),
    };
    let mut sound = crate::race_audio::prepare(vfs, &build, &sit, weather, &entrants, world_ft);
    let mut effects = crate::race_effects::prepare(vfs, &build, t.effects);
    // For "Evo particles" (race.js `createEvoParticles`: `/^EVO/.test(build.game)`, leaves on `/^AUTUMN/i`).
    effects.evo_track = build.render.game.starts_with("EVO");
    effects.autumn = sit.rsplit(['\\', '/']).next().unwrap_or("").to_uppercase().starts_with("AUTUMN");
    sound.install = t.install.clone();
    let mut replay = crate::replay::race_replay_with_detail(&sit, weather, detail_level, entrants, &build.replay, &build.sim.checkpoints);
    replay.file = replay_file.map(|r| crate::replay::ReplayFile {
        track: None,
        slot_models: replay_slot_models.unwrap_or_default(),
        names: r.vehicles.iter().map(|v| v.driver.clone()).collect(),
        replay: r,
        extension: None,
        surface_boxes: replay_surfaces,
        truck_scale: 1.0,
        conditions: None,
    });
    // A replay-only race's HUD names its vehicles (replay.js `truckTitle(replay.vehicles[i].truck)`), not the SIT
    // grid's trucks: the replay screen reads them for the Truck list and name tags (app.rs `open_replay`).
    let hud_truck_names = replay_truck_names.unwrap_or_else(|| {
        slot_models.iter().map(|&m| build.render.trucks.get(m).map(|t| t.name.clone()).unwrap_or_default()).collect()
    });
    let name = build.render.track_name.clone().or(build.render.title.clone()).unwrap_or_else(|| sit.clone());
    let hud = crate::race_hud::HudRace::new(
        crate::hud_art::HudArt::load(vfs, omc_rules::weather::lighting_preset(t.time_of_day.scene(weather)), if summit_race { "summit" } else { "circuit" }, Some((&home, &sit))).with_system_font(t.system_font),
        &hud_course,
        &build.sim.checkpoints,
        build.sim.course_open,
        hud_truck_names,
        world_ft,
    );
    Ok((
        Race {
            name,
            session,
            scene: adapted.scene,
            trucks: adapted.trucks,
            slot_models,
            names,
            sky_average: adapted.sky_average,
            ambience: adapted.ambience.clone(),
            filtered: look == Look::Enhanced,
            crushed,
            terrain,
            ground,
            seats,
            evo_engines: build.render.trucks.iter().map(|t| t.evo_engine.clone()).collect(),
            hood_eyes: build.render.trucks.iter().map(|t| Some(t.hood_eye())).collect(),
            straights,
            checkpoints,
            weather,
            time_of_day: t.time_of_day,
            world_ft,
            scene_triangles: adapted.triangles,
            replay,
            sound,
            hud,
            looks: adapted.looks,
            effects,
            sky_source: build.render.sky_source.clone(),
            evo,
            collision_boxes: crate::track_scene::collision_overlay_boxes(&build.sim, &build.render),
            sight_boxes: crate::name_sight::sight_boxes(&build.sim),
            mode_dress: dress,
            notices: truck_notices(&build.render.trucks),
            track_notices: track_notices(&build),
            surface_boxes,
            surface_models,
            loop_plates,
            blimp,
        },
        times,
    ))
}

/// A replay's vehicle models and their catalogue names, in the replay's own vehicle order (replay.js `truckTitle`):
/// the replay-only race's HUD uses the names, while the models are matched by truck file among the built ones, not by
/// the SIT grid slot.
fn replay_trucks(
    vehicles: &[openphotex::mtm::replay::MtmReplayVehicle],
    trucks: &[omc_assets::render_data::TruckRender],
    fallback_index: usize,
) -> (Vec<usize>, Vec<String>) {
    vehicles
        .iter()
        .map(|v| {
            let key = omc_assets::truck::truck_key(&v.truck);
            match trucks.iter().position(|t| t.file.eq_ignore_ascii_case(&key)) {
                Some(i) => (i, trucks[i].name.clone()),
                None => (fallback_index, String::new()),
            }
        })
        .unzip()
}

/// OMC only (OpenMTM2 says nothing: docs/OPENMTM2_BUGS.md): the race's trucks built without some of the files they
/// name (`TruckRender::missing`), each logged and returned for the race's notice the first time in a run.
pub fn truck_notices(trucks: &[omc_assets::render_data::TruckRender]) -> Vec<String> {
    let notices: Vec<String> = trucks.iter().filter_map(|t| omc_assets::truck::missing_notice(t).filter(|_| omc_assets::truck::first_notice(&t.file))).collect();
    for n in &notices {
        eprintln!("truck: {n}");
    }
    notices
}

/// The track build's messages for the race screen, each logged.
pub fn track_notices(build: &omc_assets::track::TrackBuild) -> Vec<omc_rules::strings::Notice> {
    for n in &build.notices {
        eprintln!("track: {}", n.english());
    }
    build.notices.clone()
}

/// The race type a dev run's mode stands for (`raceType`): a drag strip's, else a circuit's.
fn race_type_of(mode: &Option<String>) -> String {
    match mode.as_deref() {
        Some("drag") => "drag".into(),
        _ => "circuit".into(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sit_names() {
        assert_eq!(super::sit_path("TPARK"), "WORLD\\TPARK.SIT");
        assert_eq!(super::sit_path("TPARK.SIT"), "WORLD\\TPARK.SIT");
        assert_eq!(super::sit_path("WORLD/CHICAGO.SI3"), "WORLD\\CHICAGO.SI3");
    }

    #[test]
    fn replay_truck_titles_follow_the_replays_vehicles_not_the_sit_grid() {
        use omc_assets::render_data::TruckRender;
        use openphotex::mtm::replay::MtmReplayVehicle;
        let trucks = vec![
            TruckRender { file: "BIGFOOT.TRK".into(), name: "Big Foot".into(), ..Default::default() },
            TruckRender { file: "CRUSHER.TRK".into(), name: "Carolina Crusher".into(), ..Default::default() },
            TruckRender { file: "BEARFOOT.TRK".into(), name: "Bear Foot".into(), ..Default::default() },
        ];
        let vehicles = vec![
            MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "You".into() },
            MtmReplayVehicle { truck: "BEARFOOT.TRK".into(), driver: "Mark".into() },
            MtmReplayVehicle { truck: "CRUSHER.TRK".into(), driver: "Rich".into() },
            MtmReplayVehicle { truck: "GONE.TRK".into(), driver: "Ghost".into() },
        ];
        let (models, titles) = super::replay_trucks(&vehicles, &trucks, 0);
        assert_eq!(models, vec![0, 2, 1, 0]);
        assert_eq!(titles, vec!["Big Foot", "Bear Foot", "Carolina Crusher", ""]);
    }
}

