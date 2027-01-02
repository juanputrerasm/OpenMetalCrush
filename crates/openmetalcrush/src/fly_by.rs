//! Fly-by, ported from OpenMTM2 `src/ui/screens/fly-by.js` (not the game's): the selected track with no truck and no
//! race on it, and a camera to fly through it (omc-rules `fly_controller`, `fly_camera`, `input::fly_controls`). The
//! track is built as a race's (`load::track_race`) and drawn by the race's loop (`app`) with no trucks; its session
//! never runs. Escape pauses (Resume, Console, Options, End fly-by); the console has only what makes sense here:
//! `follow`, `flycontrols`, `map`, `weather`, `backdrop`, `overlap`, `quit`, with the console's own `music`, `sound`,
//! `distance`.
//!
//! Not yet: the level's moving objects (`game/level-movers.js` steps the trains with no simulation; here they stand) and
//! what the race does not draw yet either (the weather's rain and snow, the water's bobbing: Phase 5).

use crate::app::Race;
use crate::load::{track_race, LoadTimes, TrackRace};
use crate::panels::ConsoleCx;
use crate::race_console::{on_off, weather_names, Desk, DeskRequest, SharedDesk};
use crate::track_scene::Look;
use omc_assets::pod_set::PodSet;
use omc_rules::settings::{FlyControls, Settings};
use omc_ui::panels::console::{Command, Console};

/// The commands a fly-by registers.
pub const FLY_BY_COMMANDS: [&str; 7] = ["follow", "flycontrols", "map", "weather", "backdrop", "overlap", "quit"];

/// Where the camera starts: this far behind the course's first point and this high above the ground, ft.
pub const START_BACK_FT: f64 = 60.0;
pub const START_UP_FT: f64 = 40.0;

/// The track to fly through, in `weather`.
pub fn build(vfs: &PodSet, settings: &Settings, track: &omc_rules::catalog::CatalogTrack, weather: i32, tile_overlap: Option<bool>) -> Result<(Race, LoadTimes), String> {
    let look = if settings.look.as_str() == "classic" { Look::Classic } else { Look::Enhanced };
    let t = TrackRace {
        time_of_day: settings.time_of_day.for_track(track.weather_mask),
        heli_response: settings.heli_response,
        game_mode: None,
        sit: &track.path,
        scope: track.scope.as_deref(),
        weather,
        truck: None,
        replay: None,
        surface_boxes: None,
        // OpenMTM2's fly-by has no blimp.
        blimp: None,
        rules: "omtm2".into(),
        difficulty: 2,
        look,
        detail_level: settings.detail_level as f64,
        install: Some(crate::game_folder::game_folder(&settings.mounts)),
        tile_overlap,
        mode: None,
        // A fly-by throws nothing.
        effects: false,
        visuals: omc_rules::visuals::track_visuals(settings, weather, track.weather_mask),
        texture_size: settings.texture_size,
        normals: omc_rules::settings::cp4_normals_of(settings),
        cp3_shading: (settings.reflections, settings.cp4_normal_map_strength),
        waterfalls: settings.cp4_waterfalls,
        shadow_shells: settings.cp4_shadow_shells,
        realistic_crush: false,
        crush_models: false,
        veg_grass: omc_rules::options_lists::grass_level(settings) > 0,
        grass_level: omc_rules::options_lists::grass_level(settings),
        evo_life: settings.evo_life,
        droplets: settings.cp4_waterfall_droplets,
        race_line: settings.race_line,
        original_backdrops: settings.original_backdrops, txv_ambience: omc_rules::settings::txv_ambience_of(settings),
        system_font: settings.system_font,
        pbr: settings.pbr_materials.then(|| {
            let install = crate::game_folder::game_folder(&settings.mounts);
            crate::storage::Storage::new().load_material_packs(settings, &[], Some(&install))
        }),
        dump_materials: None,
    };
    track_race(vfs, t, LoadTimes::default())
}

/// The camera's start: behind the course's first point looking along it, or the middle of the world (`startAt`).
pub fn start_pose(straights: &[omc_rules::cameras::Straight], world_ft: f64, ground: &dyn Fn(f64, f64) -> f64) -> ([f64; 3], f64) {
    let (first, ahead) = match straights.first() {
        Some(s) => (s.start_ft, s.end_ft),
        None => ([world_ft / 2.0, 0.0, world_ft / 2.0], [world_ft / 2.0, 0.0, world_ft / 2.0 + 100.0]),
    };
    let yaw = (ahead[0] - first[0]).atan2(ahead[2] - first[2]);
    let x = first[0] - yaw.sin() * START_BACK_FT;
    let z = first[2] - yaw.cos() * START_BACK_FT;
    ([x, ground(x, z) + START_UP_FT, z], yaw)
}

/// The console's banner in a fly-by (`banner`), with the camera's position. OpenMTM2's has no position
/// (docs/OPENMTM2_BUGS.md).
pub fn banner(d: &Desk) -> String {
    let scheme = d.fly_scheme.unwrap_or_default();
    format!(
        "{}\nFly-by: {} ({}), {} controls\nCamera X:{} Y:{} Z:{}\nType help for commands",
        crate::product::watermark(),
        d.track_name,
        d.track_file,
        scheme.label(),
        d.pos[0].round(),
        d.pos[1].round(),
        d.pos[2].round()
    )
}

/// The fly-by's console commands over the desk (`commands`). The scheme and following are answered by the race from
/// the desk's requests.
pub fn register(console: &mut Console<ConsoleCx>, desk: &SharedDesk) {
    let d = desk.clone();
    console.register(
        "follow",
        Command::new(Some("follow <0|1>"), "carries the camera along the track's course (the T key)", move |_, args, _| {
            let mut d = d.borrow_mut();
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: follow <0|1>. Now {}.", if d.flying { "on" } else { "off" }))) };
            d.requests.push(DeskRequest::Follow(on));
            Ok(None)
        }),
    );
    let schemes: Vec<&str> = FlyControls::ALL.iter().map(|s| s.as_str()).collect();
    let usage = format!("flycontrols <{}>", schemes.join("|"));
    let d = desk.clone();
    console.register(
        "flycontrols",
        Command::new(Some(&usage.clone()), "how the camera is flown", move |cx: &mut ConsoleCx, args, _| {
            let word = args.first().map(|w| w.to_lowercase()).unwrap_or_default();
            let Some(next) = FlyControls::ALL.iter().copied().find(|s| s.as_str() == word) else {
                let now = cx.settings.fly_controls;
                return Ok(Some(format!("Usage: {usage}. Now {}: {}.", now.as_str(), omc_rules::input::fly_controls::fly_help(now))));
            };
            d.borrow_mut().requests.push(DeskRequest::Scheme(next));
            Ok(Some(format!("{}: {}.", next.label(), omc_rules::input::fly_controls::fly_help(next))))
        })
        .with_complete(|_, _| FlyControls::ALL.iter().map(|s| s.as_str().to_string()).collect()),
    );
    let d = desk.clone();
    let dm = desk.clone();
    console.register(
        "map",
        Command::new(Some("map <sit>"), "changes the track, by its SIT's name or its title", move |_, _, rest| {
            let mut d = d.borrow_mut();
            if rest.is_empty() {
                return Ok(Some(format!("Usage: map <sit>. Now {}.", d.track_file)));
            }
            let Some(track) = d.catalog.as_ref().and_then(|c| crate::race_console::find_track(c, rest)).cloned() else {
                return Ok(Some(format!("No track named {}.", rest.trim().to_uppercase())));
            };
            d.requests.push(DeskRequest::FlyBy(track.key().to_string(), None, None));
            Ok(Some(format!("Loading {}.", track.name)))
        })
        .with_complete(move |_, _| dm.borrow().catalog.as_ref().map(|c| c.tracks.iter().map(|t| t.key().rsplit_once('.').map(|(s, _)| s).unwrap_or(t.key()).to_lowercase()).collect()).unwrap_or_default()),
    );
    let d = desk.clone();
    let names = weather_names();
    let help = format!("changes the weather: {}", names.iter().enumerate().map(|(i, n)| format!("{i} {n}")).collect::<Vec<_>>().join(", "));
    console.register(
        "weather",
        Command::new(Some("weather <n|name> [dusk|night|pitchblack]"), &help, move |_, _, rest| {
            let mut d = d.borrow_mut();
            let Some(w) = omc_rules::weather::weather_by_name(rest) else {
                let now = omc_rules::weather::weather_name(d.weather).to_lowercase().replace(',', "");
                return Ok(Some(format!("Usage: weather <0-{}|{}> [dusk|night|pitchblack]. Now {} {now}.", omc_rules::weather::WEATHER_CODES - 1, weather_names().join("|"), d.weather)));
            };
            d.requests.push(DeskRequest::Weather(w));
            Ok(Some(format!("Weather: {}.", omc_rules::weather::weather_name(w))))
        })
        .with_complete(|_, _| weather_names()),
    );
    let d = desk.clone();
    console.register(
        "backdrop",
        Command::new(Some("backdrop <0|1>"), "the track's backdrop models on or off (loads the track again)", move |cx: &mut ConsoleCx, args, _| {
            let mut d = d.borrow_mut();
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: backdrop <0|1>. Now {}.", if cx.settings.backdrops { "on" } else { "off" }))) };
            cx.settings.backdrops = on;
            cx.saved = true;
            again(&mut d, None);
            Ok(Some(format!("Backdrop {}.", if on { "on" } else { "off" })))
        }),
    );
    let d = desk.clone();
    console.register(
        "overlap",
        Command::new(Some("overlap <0|1>"), "the ground tiles' two-pixel overlap on or off, for this visit (loads the track again)", move |_, args, _| {
            let mut d = d.borrow_mut();
            let Some(on) = on_off(args.first()) else { return Ok(Some(format!("Usage: overlap <0|1>. Now {}.", if d.tile_overlap { "on" } else { "off" }))) };
            again(&mut d, Some(on));
            Ok(Some(format!("Overlap {}.", if on { "on" } else { "off" })))
        }),
    );
    let d = desk.clone();
    console.register(
        "quit",
        Command::new(None, "back to the Races screen", move |_, _, _| {
            d.borrow_mut().requests.push(DeskRequest::Quit);
            Ok(None)
        }),
    );
}

/// The fly-by again on its track in its weather (`again`).
fn again(d: &mut Desk, overlap: Option<bool>) {
    let (file, weather) = (d.track_file.clone(), d.weather);
    d.requests.push(DeskRequest::FlyBy(file, Some(weather), overlap));
}

/// The console's commands taken off again.
pub fn unregister(console: &mut Console<ConsoleCx>) {
    for n in FLY_BY_COMMANDS {
        console.unregister(n);
    }
}

#[cfg(test)]
mod tests {
    /// A fly-by over Farm Road 29 on the stock install: the track built, the camera's start above its ground.
    #[test]
    fn a_fly_by_on_the_stock_install() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let Ok(install) = omc_assets::install::mount_install(&root.join("mtm2")) else { return };
        let catalog = omc_assets::catalog::build_catalog(&install.pods);
        let Some(track) = catalog.track("TPARK.SIT").cloned() else { return };
        let (race, _) = super::build(&install.pods, &omc_rules::settings::Settings::default(), &track, 1, None).unwrap();
        assert_eq!(race.weather, 1);
        let terrain = race.terrain.as_ref();
        let ground = |x: f64, z: f64| terrain.map(|t| openphotex_sim::mtm2::terrain_height_at(t, x, z)).unwrap_or(0.0);
        let (pos, _) = super::start_pose(&race.straights, race.world_ft, &ground);
        assert!((pos[1] - ground(pos[0], pos[2]) - super::START_UP_FT).abs() < 1e-6);
    }

    #[test]
    fn the_camera_starts_behind_the_course_looking_along_it() {
        let s = [omc_rules::cameras::Straight { start_ft: [100.0, 0.0, 100.0], end_ft: [100.0, 0.0, 200.0] }];
        let (pos, yaw) = super::start_pose(&s, 8192.0, &|_, _| 10.0);
        assert!((pos[2] - 40.0).abs() < 1e-9 && (pos[1] - 50.0).abs() < 1e-9 && yaw.abs() < 1e-12);
    }
}
