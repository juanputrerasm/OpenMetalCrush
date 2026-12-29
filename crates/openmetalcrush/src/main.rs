//! OpenMetalCrush, the desktop port of OpenMTM2 (`src/app/`).

mod app;
mod bench;
mod classic_effects;
mod cli;
mod combat_layout;
mod debug_scene;
mod drag_pass;
mod evo_scenery;
mod load;
mod loose_parts;
mod menu_preview;
mod menu_race;
mod menu_sound;
mod name_sight;
mod net;
mod net_console;
mod net_test;
mod nn_autopilot;
mod pads;
mod fly_by;
mod game_folder;
mod gold;
mod hitch_log;
mod hud_art;
mod hud_draw;
mod kpodman_lite;
mod panels;
mod party_layout;
mod pause_menu;
mod pod_downloads;
mod product;
mod race_audio;
mod race_chat;
mod race_ground;
mod race_console;
mod race_effects;
mod race_hud;
mod race_looks;
mod race_mode;
mod crushed_cars;
mod race_scene;
mod race_net;
mod race_settings;
mod replay;
mod replay_bar;
mod replay_race;
mod saved_races;
mod screens;
mod sim_thread;
mod storage;
mod tire_debris;
mod track_scene;
mod triple;
mod truck_damage;
mod truck_flags;
mod user_data;
mod video;
mod vr;
mod vr_pane;
mod weather_art;

use omc_rules::cameras::Straight;
use std::path::PathBuf;
use std::time::Instant;

/// A recorded session's init payload (as omc-sim's tests read it).
fn load_fixture(dir: Option<&str>, case: &str) -> Result<omc_sim::SessionInit, String> {
    let root = dir
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("OMC_SIM_FIXTURES").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sim"));
    let path = root.join(case).join("init.json");
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// The `--fixture` dev path: a recorded session drawn as the debug view.
fn fixture_race(args: &cli::Args, case: &str) -> Result<(app::Race, load::LoadTimes), String> {
    let t = Instant::now();
    let mut init = load_fixture(args.fixtures.as_deref(), case)?;
    let nn_mode = omc_rules::settings::Settings::default().nn_autopilot;
    if nn_autopilot::enabled(&nn_mode) {
        nn_autopilot::apply_to_init(&mut init, Some(0), &nn_mode, &[]);
    }
    let terrain = debug_scene::terrain_of(&init);
    let straights: Vec<Straight> = init.course.as_ref().map(|c| c.iter().map(|s| Straight { start_ft: s.start_ft, end_ft: s.end_ft }).collect()).unwrap_or_default();
    let checkpoints = init.race.as_ref().map(|r| r.checkpoints.len()).unwrap_or(0);
    let weather = init.weather.unwrap_or(0);
    let session = omc_sim::Session::new(init.clone()).map_err(|e| format!("{case}: {e}"))?;
    let (scene, trucks) = debug_scene::build(&init, &session, terrain.as_ref());
    let world_ft = session.world.world_ft;
    let n = trucks.len();
    let scene_triangles = scene.terrain.iter().map(|m| m.triangle_count() as u64).sum::<u64>()
        + scene.objects.iter().map(|o| (o.mesh.triangle_count() * o.placements.len()) as u64).sum::<u64>();
    let race = app::Race {
        name: case.to_string(),
        session,
        scene,
        trucks,
        slot_models: (0..n).collect(),
        names: (0..n).map(|i| if i == 0 { "You".to_string() } else { format!("Truck {}", i + 1) }).collect(),
        sky_average: omc_render::fog::sky_average(&[]),
        ambience: None,
        filtered: false,
        crushed: None,
        terrain,
        ground: None,
        seats: Vec::new(),
        hood_eyes: Vec::new(),
        evo_engines: Vec::new(),
        straights,
        checkpoints,
        weather,
        world_ft,
        scene_triangles,
        replay: Default::default(),
        sound: Default::default(),
        hud: Default::default(),
        looks: Default::default(),
        effects: Default::default(),
        sky_source: None,
        evo: None,
        collision_boxes: Default::default(),
        sight_boxes: Default::default(),
        mode_dress: None,
        notices: Vec::new(),
        track_notices: Vec::new(),
        surface_boxes: Vec::new(),
        surface_models: None,
        blimp: false,
    };
    Ok((race, load::LoadTimes { stages: vec![("fixture", t.elapsed().as_secs_f64() * 1e3)] }))
}

fn race(args: &cli::Args) -> Result<(app::Race, load::LoadTimes), String> {
    match args.fixture.as_deref() {
        Some(case) => fixture_race(args, case),
        None => load::race(args),
    }
}

/// The event loop. Hidden (`--hidden`, the test runs), on macOS the app may never be activated: no Dock icon, no menu
/// bar, the focus left where it is.
fn event_loop(hidden: bool) -> Result<winit::event_loop::EventLoop<()>, winit::error::EventLoopError> {
    let mut b = winit::event_loop::EventLoop::builder();
    #[cfg(target_os = "macos")]
    if hidden {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        b.with_activation_policy(ActivationPolicy::Prohibited).with_activate_ignoring_other_apps(false).with_default_menu(false);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = hidden;
    b.build()
}

/// Windows wakes sleeping threads on a 15.6 ms timer by default, so a sleep or a wait with a timeout (the session's
/// thread waiting for its next step, the frame rate limit's wait) can come up to 15.6 ms late. One millisecond for the
/// whole run, as games do; Windows restores it when the process ends.
#[cfg(windows)]
fn fine_timer() {
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(period: u32) -> u32;
    }
    // SAFETY: a plain Win32 call with no pointers; it only sets the process's timer resolution.
    unsafe {
        timeBeginPeriod(1);
    }
}

#[cfg(not(windows))]
fn fine_timer() {}

fn main() {
    let launched = Instant::now();
    fine_timer();
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{}\n\n{e}", product::watermark());
            std::process::exit(2);
        }
    };
    game_folder::init(&args);
    if let Err(e) = nn_autopilot::init(&args) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // The graphics API (Windows), before anything asks for the GPU.
    let api = args.graphics_api.unwrap_or_else(|| storage::Storage::new().load_settings().graphics_api);
    omc_render::choose_backend(match api {
        omc_rules::settings::GraphicsApi::Auto => omc_render::BackendChoice::Auto,
        omc_rules::settings::GraphicsApi::Dx12 => omc_render::BackendChoice::Dx12,
        omc_rules::settings::GraphicsApi::Vulkan => omc_render::BackendChoice::Vulkan,
    });
    // Error reports to the config folder's logs, and a message box for a panic that takes the window down.
    panels::install_panic_hook(storage::Storage::new(), args.hidden());
    // Without a race to start at once, the game: the menus (`screens`).
    let direct = args.track.is_some() || args.fixture.is_some() || args.replay.is_some() || (!args.pods.is_empty() && args.menu.is_none());
    if !direct {
        let event_loop = match event_loop(args.hidden()) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("{}: {e}", product::NAME);
                std::process::exit(1);
            }
        };
        let mut game = screens::Game::new(args, launched);
        if let Err(e) = event_loop.run_app(&mut game) {
            eprintln!("{}: {e}", product::NAME);
            std::process::exit(1);
        }
        std::process::exit(game.exit_code);
    }
    let (race, times) = match race(&args) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{}\n\n{e}", product::watermark());
            std::process::exit(2);
        }
    };
    let event_loop = match event_loop(args.hidden()) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{}: {e}", product::NAME);
            std::process::exit(1);
        }
    };
    let mut app = app::App::new(args, launched, race, times);
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("{}: {e}", product::NAME);
        std::process::exit(1);
    }
    std::process::exit(app.exit_code);
}
