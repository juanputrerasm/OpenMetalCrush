//! The window and the race loop, ported from OpenMTM2 `src/ui/screens/race.js` (its frame `loop`, the keys, the camera
//! and the end of the race) and `src/app/main.js`'s start-up, on winit instead of the page. The simulation runs on its
//! own thread (`sim_thread`); this thread reads the input, places the camera, draws and shows the HUD.

use crate::bench::{peak_rss, Bench};
use crate::cli::Args;
use crate::pads::Pads;
use crate::race_hud::{self, HudState};
use crate::sim_thread::{self, SimCommand, SimFrame, SimHandle, TruckFrame};
use omc_render::fog::track_fog;
use omc_render::frame::nearest_copy;
use omc_sim::heli_flight::HeliVisual;
use omc_render::{interpolate_pose, CameraInput, FrameInput, Light, RenderOptions, Renderer, TrackScene, TruckDraw, TruckModel};
use omc_rules::camera_rig::{CameraRig, CameraWorld, RigSettings, ViewKeys, WatchedTruck};
use omc_rules::cameras::{course_centroid, Straight};
use omc_rules::input::drive::drive_input;
use omc_rules::input::gamepad::GamepadInput;
use omc_rules::input::keyboard::KeyboardInput;
use omc_rules::input::rumble::{Rumble, RumbleSample, RumbleTire};
use omc_rules::race_end::{camera_after_end, EndTruck, RaceEnd};
use omc_sim::session::{Command, Keys};
use omc_sim::{StepInput, STEP};
use openphotex_sim::mtm2::{terrain_height_at, Mtm2Terrain};
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};


/// What a race needs before the window opens: the session (started on its thread once the window is up), the picture
/// and the cameras' world.
pub struct Race {
    pub name: String,
    pub session: omc_sim::Session,
    pub scene: TrackScene,
    /// The truck models built, and the one each grid slot drives.
    pub trucks: Vec<TruckModel>,
    pub slot_models: Vec<usize>,
    pub names: Vec<String>,
    /// The sky art's mean colour, the clear day's haze (sRGB 0..1).
    pub sky_average: [f32; 3],
    /// The track's own sky, haze and light (omc-rules `ambience`): its haze in Clear weather.
    pub ambience: Option<omc_rules::ambience::Ambience>,
    /// The enhanced look's filtered textures.
    pub filtered: bool,
    pub terrain: Option<Mtm2Terrain>,
    /// The drawn ground with Smooth terrain (`race_ground`), and each truck model's wheels to seat on it.
    pub ground: Option<std::sync::Arc<crate::race_ground::RaceGround>>,
    pub seats: Vec<crate::race_ground::Seat>,
    /// Each built truck's Hood eye (by render model), an Evolution vehicle's (`cameras::evo_hood_eye`; OMC only).
    pub hood_eyes: Vec<Option<[f64; 3]>>,
    pub straights: Vec<Straight>,
    pub checkpoints: usize,
    pub weather: i32,
    pub world_ft: f64,
    pub scene_triangles: u64,
    /// The instant replay's set-up, and a replay file to play (`crate::replay`).
    pub replay: crate::replay::RaceReplay,
    /// What the race's sound needs of its build (`crate::race_audio`).
    pub sound: crate::race_audio::RaceSound,
    /// What the HUD draws with (`race_hud`).
    pub hud: crate::race_hud::HudRace,
    /// The lamps, the 3D cockpits and the drag tree (`track_scene::RaceLooks`).
    pub looks: crate::track_scene::RaceLooks,
    /// What "Rich particles" reads of the track (`race_effects`).
    pub effects: crate::race_effects::EffectsWorld,
    /// What another weather's sky is made from, for a weather changed in the race (`updateSky`).
    pub sky_source: Option<omc_assets::render_data::SkySource>,
    /// 4x4 Evolution's grass and AI life's birds (`evo_scenery`).
    pub evo: Option<crate::evo_scenery::EvoScenery>,
    /// GOLD's collision boxes and ramps (`track_scene::collision_boxes`), drawn once Ctrl+B asks.
    pub collision_boxes: Vec<omc_render::collision_overlay::OverlayBox>,
    /// The fixed objects that hide a truck's name tag (`name_sight`).
    pub sight_boxes: crate::name_sight::SightBoxes,
    /// What the extension mode draws (`extensionDress`) in a `--game-mode` race; the menus' races keep theirs in
    /// `menu_race::Built::mode`.
    pub mode_dress: Option<serde_json::Value>,
    /// OMC only: the race's trucks built without some of their files (`load::truck_notices`), told as it starts.
    pub notices: Vec<String>,
    /// The track build's messages (`build.notices`: a missing `.CL0`, the waterfalls, a track past CP4's counts), said
    /// as the race begins (race.js, not in the demo).
    pub track_notices: Vec<omc_rules::strings::Notice>,
    /// The models the session registered as Community Patch 4 surface boxes (.SRF), as indices in the build's boxes
    /// (race.js `surfaceBoxes`; a replay's own, which a .rpl file does not carry), and their mesh (race.js and replay.js
    /// `surfaceModelsFromBuild`): CP4 beta 0.54 hotfix 4's chase cameras keep out of them and follow a truck round a
    /// loop of them, and the racing line lies on them.
    pub surface_boxes: Vec<usize>,
    pub surface_models: Option<std::sync::Arc<omc_sim::mesh_ground::MeshGround>>,
    /// MTM2's blimp flies this race (race.js `hasBlimp`, and OMC's Options, Advanced, MTM2 "Blimp"): its model is in
    /// `scene.blimp`.
    pub blimp: bool,
}

/// How a race the menus started is left besides its end (race.js `leave`, `restart`, `router.go`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RaceExit {
    /// The race again with this request (Restart race, the console's restarts), the tiles' overlap when set.
    Restart(Box<omc_ui::bitmap::context::RaceRequest>, Option<bool>),
    /// End race, `quit`: back to the Races screen (the tournament's in a tournament).
    Leave,
    /// `tourney`: the tournament at this event.
    Tourney(usize),
    /// A fly-by again (`fly_by`): the track's file, the weather (None: Random), the tiles' overlap.
    FlyBy(String, Option<i32>, Option<bool>),
}

/// What the race keeps of the menus' request for Save race, the console and the results (`params`).
pub(crate) struct MenuRace {
    pub catalog: std::rc::Rc<omc_rules::catalog::Catalog>,
    pub built: crate::menu_race::Built,
}

struct Running {
    window: Arc<Window>,
    renderer: Renderer,
    sim: SimHandle,
    frame: SimFrame,
}

pub struct App {
    args: Args,
    launched: Instant,
    /// Options' frame rate limit (`FramePacer`).
    pacer: FramePacer,
    race: Option<Race>,
    run: Option<Running>,
    // The race's own state, kept here (race.js's closure).
    rig: CameraRig,
    keyboard: KeyboardInput,
    /// The pad's buttons last frame, and the keys its race buttons hold down (`pad_race_keys`).
    pad_prev: Vec<bool>,
    pad_held_keys: Vec<String>,
    modifiers: ModifiersState,
    pads: Pads,
    gamepad: GamepadInput,
    rumble: Rumble,
    race_end: RaceEnd,
    end_target: usize,
    finish_sent: bool,
    paused: bool,
    /// The caption bar's message, when it came and its seconds (race.js `caption.show(text, seconds)`).
    caption: Option<(String, Instant, f64)>,
    /// The race HUD in the game's look (`race_hud`).
    race_hud: race_hud::RaceHud,
    names: Vec<String>,
    draw_anchor: Option<[f64; 3]>,
    last_frame_end: Option<Instant>,
    last_frame_began: Option<Instant>,
    last_cursor: Option<(f64, f64)>,
    /// The mouse buttons held on the picture, a bit each (race.js `e.buttons`): "Click to look" looks only while one is.
    mouse_held: u8,
    fps: (f64, u32, Instant),
    fps_shown: Option<f64>,
    // The bench.
    first_frame: Option<Instant>,
    /// Frames whose trucks were held at the newest tick's pose because it did not reach the frame's time (a late sim
    /// tick, seen as a stutter), and the most time held, ms (the harness's `simHeld`).
    held: (u32, f64),
    /// The last frame's time, ms since launch (`frameTime`: the refresh it was drawn for with V-sync on).
    last_drawn_ms: Option<f64>,
    /// The display's refresh interval, ms, and when it was last asked of the monitor.
    refresh_ms: (Option<f64>, Option<Instant>),
    /// Real elapsed time between redraws for the FPS counter, independent of the simulation clock.
    counted_dt: f64,
    /// The harness's weather change was made (`OMC_SHOT_WEATHER`).
    weather_shot: bool,
    /// The harness's rescues pressed so far (`OMC_SHOT_HELI`).
    heli_shots: u32,
    /// The harness's collision boxes shown (`OMC_SHOT_BOXES`).
    boxes_shot: bool,
    bench: Option<Bench>,
    frozen: bool,
    offscreen_frames: u64,
    pub exit_code: i32,
    straights: Vec<Straight>,
    /// MTM2's blimp (omc-rules `blimp`, race.js `createBlimp`): wanted this race, and its flight once the first frame
    /// has the drawn ground to fly over.
    blimp_wanted: bool,
    blimp: Option<omc_rules::blimp::Blimp>,
    /// The race's surface models (`Race::surface_boxes`, `Race::surface_models`; CP4 beta 0.54 hotfix 4).
    surface_boxes: Vec<usize>,
    surface_models: Option<std::sync::Arc<omc_sim::mesh_ground::MeshGround>>,
    terrain: Option<Mtm2Terrain>,
    ground: Option<std::sync::Arc<crate::race_ground::RaceGround>>,
    seats: Vec<crate::race_ground::Seat>,
    /// `Race::hood_eyes`.
    hood_eyes: Vec<Option<[f64; 3]>>,
    /// 4x4 Evolution's grass and AI life's birds this race (`evo_scenery`).
    evo: Option<crate::evo_scenery::EvoScenery>,
    /// GOLD's collision boxes (Ctrl+B), this race's.
    collision_boxes: Vec<omc_render::collision_overlay::OverlayBox>,
    /// The fixed objects that hide a truck's name tag (`name_sight`), this race's.
    sight_boxes: crate::name_sight::SightBoxes,
    /// The ground's weather (render/ground-surface.js `set`, `update`): how much of the snow is down, which lifts what
    /// follows the ground (`race_ground` `surface_at`).
    ground_clock: omc_render::ground::GroundClock,
    checkpoints: usize,
    weather: i32,
    world_ft: f64,
    name: String,
    truck_count: usize,
    triangles_loaded: u64,
    slot_models: Vec<usize>,
    sky_average: [f32; 3],
    /// The track's own haze in Clear weather (`omc_render::fog::track_fog`).
    ambience: Option<omc_rules::ambience::Ambience>,
    load_times: crate::load::LoadTimes,
    /// The race's replay set-up, and the replay being played over the paused race (`crate::replay`).
    replay_setup: crate::replay::RaceReplay,
    replay: Option<crate::replay::ReplayView>,
    /// The settings and the egui panels (Options, POD manager, console, error dialog; `panels`).
    pub(crate) shell: crate::panels::Shell,
    /// Started from the menus (`screens`): Escape ends the race for the results, a demo ends at any key.
    pub(crate) menu_flow: Option<MenuFlow>,
    /// The sound and the videos (`race_audio`).
    pub(crate) audio: crate::race_audio::AppAudio,
    /// What the menus' race was built from (`from_menus`).
    menu_race: Option<MenuRace>,
    /// A loaded race's state, put back once the session runs (Load race, race.js `params.resume`).
    pub(crate) resume: Option<(omc_rules::saved_race::SavedRaceState, Vec<u32>)>,
    /// Crash damage: whether the physics has it (not MTM1's), the race's truck models and their bodies as dented.
    crash_physics: bool,
    truck_models: Vec<TruckModel>,
    body_dents: crate::truck_damage::BodyDents,
    /// A film has drawn its own dents on the trucks: the race's go back when it closes.
    bodies_lent: bool,
    /// Each truck's lamp switch (game/truck-lights.js; the Headlights key switches the player's).
    lamps: Vec<u8>,
    /// What the trucks throw up and leave behind, with "Rich particles" (`race_effects`), and the newest tick whose
    /// contacts were thrown.
    effects: Option<crate::race_effects::RaceEffects>,
    hits_seen: u64,
    /// OMC's wet and dirty trucks (omc-rules `truck_grime`), each truck's, while "Wet and dirty trucks" was on as the
    /// race loaded.
    grime: Option<Vec<omc_rules::truck_grime::Grime>>,
    /// With "Rich particles" off, the game's own dust, tracks, sparks and drops (`classic_effects`).
    classic: Option<crate::classic_effects::ClassicEffects>,
    /// 4x4 Evolution's and MTM1's tire debris, where the race throws them (`tire_debris`).
    debris: Option<crate::tire_debris::TireDebris>,
    /// What the extension mode draws (`race_scene`: render/extensions/loader.js), for a mode that draws.
    race_scene: Option<crate::race_scene::RaceScene>,
    /// The settings the race reads (`race_settings`), fixed at its start as race.js reads them at mount.
    pad_settings: crate::race_settings::PadSettings,
    /// The pause menu, the console's desk, GOLD, the free camera and the GOLD prompt.
    pause_menu: crate::pause_menu::PauseMenu,
    /// The gamepad on the pause menu (ui/gamepad-nav.js): polled every frame so a held button is no fresh press.
    pause_pad: omc_ui::bitmap::nav::PadNav,
    desk: crate::race_console::SharedDesk,
    gold: crate::gold::Gold,
    /// When the views' tilts and zooms the keys or the wheel last changed are written (`keep_camera`).
    camera_save_at: Option<Instant>,
    flyer: Option<omc_rules::fly_controller::FlyController>,
    /// The message table the free camera and the replay were given (`Shell::strings_generation`).
    strings_seen: u64,
    /// Spectator mode, or the player out of the race (Leave and watch): the race is watched (`watching`).
    watching: bool,
    /// The player drives a 4x4 Evolution vehicle on its own figures (race.js `playerEvo`): the 4WD indicator.
    player_evo: bool,
    /// The cockpit view shows MTM2's dashboard (race.js `fullCockpit`): not for a CPR car or a 4x4 Evolution truck, whose
    /// gears MTM2's three-gear shifter cannot show; they get the chase view's gauges and gear strip in its place.
    full_cockpit: bool,
    /// The transfer case last shown (race.js `shownTransfer`), so that a Drive Mode press is answered in the caption.
    shown_transfer: Option<i32>,
    left_race: bool,
    leave_used: bool,
    /// A watched race that is over waits for the pause menu's Results (`watchedOver`).
    watched_over: bool,
    mode_action: Option<String>,
    /// Wheels damage's news for the player (race.js `looseWheelsFrame`).
    wheels_news: crate::race_mode::WheelsNews,
    prompt: Option<String>,
    shot: Option<String>,
    overlay: Vec<String>,
    /// A race without the menus asked to end (End race): the window closes.
    quit_requested: bool,
    /// The news shown: the checkpoint missed now, the final lap said (`wasMissed`, `finalLapShown`).
    news: (bool, bool),
    /// The extension mode the race plays (`race_mode`), what the HUD draws of it this frame, the Names key's mode for
    /// this race when the mode set it (`namesMode`), and Time Attack's best lap banked on leaving (`bankTimeAttack`).
    pub(crate) mode: Option<crate::race_mode::RaceMode>,
    mode_hud: crate::race_mode::ModeHud,
    names_mode: Option<u32>,
    pub(crate) banked: Option<omc_rules::hall_of_fame::HallEntry>,
    /// The camera's place and direction last frame, where the free camera starts.
    last_camera: ([f64; 3], [f64; 3]),
    /// The lamps, the 3D cockpits and the drag tree of the race (`track_scene::RaceLooks`).
    looks: crate::track_scene::RaceLooks,
    /// The rear-view mirror's frames (race.js `mirrorTick`: drawn every other one).
    mirror_tick: u32,
    /// The drag tree's lamps as last painted (render/drag-tree-lamps.js `shown`).
    tree_shown: Option<[u32; 2]>,
    /// The lamps' blink and spin clock, ms (race.js `lampClockMs`).
    lamp_clock_ms: f64,
    /// The weather's lightning (weather-scene.js), and the random numbers its bolts take.
    lightning: omc_rules::lightning::Lightning,
    weather_random: Box<dyn FnMut() -> f64 + Send>,
    /// The enhanced look: the sun, the moon and the lens flare are drawn.
    enhanced: bool,
    /// The install and what another weather's sky is made from (race.js `setWeather`: `updateSky`).
    sky_source: Option<(omc_assets::pod_set::PodSet, omc_assets::render_data::SkySource)>,
    /// A network race (race.js `params.net`): the link and its glue, the chat over the race, the results once the
    /// barrier gave the others' own (`race_net`, `race_chat`).
    pub(crate) net: Option<crate::race_net::RaceNet>,
    chat: Option<crate::race_chat::RaceChat>,
    net_results: Option<omc_sim::session::RaceView>,
    /// The hidden harness's network race (`net_test`): leave it after this long.
    pub(crate) net_test_leave: Option<Instant>,
}

impl App {
    pub fn new(args: Args, launched: Instant, race: Race, load_times: crate::load::LoadTimes) -> App {
        let names = race.names.clone();
        // `--game-mode` (a dev check): the mode's HUD over a `--track` race; the menus' races set theirs in
        // `menu_race_from`.
        let dev_mode = args.game_mode.as_deref().and_then(omc_rules::extensions::extension_by_id).filter(|m| omc_rules::extensions::is_ported(m.id)).map(|m| {
            let track = args.track.clone().unwrap_or_default();
            crate::race_mode::RaceMode::new(m, race.mode_dress.clone(), false, (&track, &race.name), ("", ""), names.first().map_or("", |s| s.as_str()), 2, None)
        });
        let rig = CameraRig::new(RigSettings { camera_system: args.camera_system.clone(), ..Default::default() }, args.view);
        App {
            pacer: FramePacer::default(),
            rig,
            keyboard: KeyboardInput::new(None),
            pad_prev: Vec::new(),
            pad_held_keys: Vec::new(),
            modifiers: ModifiersState::default(),
            pads: Pads::new(),
            gamepad: GamepadInput::new(),
            rumble: Rumble::new(Box::new(xorshift(0x9e37_79b9_7f4a_7c15))),
            race_end: RaceEnd::default(),
            end_target: 0,
            finish_sent: false,
            paused: false,
            caption: None,
            names,
            draw_anchor: None,
            last_frame_end: None,
            last_frame_began: None,
            last_cursor: None,
            mouse_held: 0,
            fps: (0.0, 0, Instant::now()),
            fps_shown: None,
            first_frame: None,
            held: (0, 0.0),
            last_drawn_ms: None,
            refresh_ms: (None, None),
            counted_dt: 0.0,
            weather_shot: false,
            heli_shots: 0,
            boxes_shot: false,
            bench: None,
            frozen: false,
            offscreen_frames: 0,
            exit_code: 0,
            straights: race.straights.clone(),
            blimp_wanted: race.blimp && !race.straights.is_empty(),
            blimp: None,
            surface_boxes: race.surface_boxes.clone(),
            surface_models: race.surface_models.clone(),
            terrain: race.terrain.clone(),
            evo: None,
            collision_boxes: Vec::new(),
            sight_boxes: Default::default(),
            ground: race.ground.clone(),
            seats: race.seats.clone(),
            hood_eyes: race.hood_eyes.clone(),
            ground_clock: omc_render::ground::GroundClock::default(),
            checkpoints: race.checkpoints,
            race_hud: race_hud::RaceHud::new(race.hud.clone()),
            weather: race.weather,
            lightning: omc_rules::lightning::Lightning::new(0.5),
            weather_random: Box::new(xorshift(0x5851_f42d_4c95_7f2d)),
            enhanced: race.filtered,
            sky_source: race.sound.vfs.clone().zip(race.sky_source.clone()),
            world_ft: race.world_ft,
            name: race.name.clone(),
            truck_count: race.slot_models.len(),
            triangles_loaded: race.scene_triangles,
            slot_models: race.slot_models.clone(),
            sky_average: race.sky_average,
            ambience: race.ambience.clone(),
            load_times,
            replay_setup: race.replay.clone(),
            replay: None,
            args,
            launched,
            race: Some(race),
            run: None,
            shell: crate::panels::Shell::load(),
            menu_flow: None,
            audio: Default::default(),
            menu_race: None,
            resume: None,
            crash_physics: false,
            truck_models: Vec::new(),
            body_dents: Default::default(),
            bodies_lent: false,
            lamps: Vec::new(),
            effects: None,
            hits_seen: 0,
            grime: None,
            classic: None,
            debris: None,
            race_scene: None,
            pad_settings: crate::race_settings::PadSettings::of(&omc_rules::settings::Settings::default()),
            pause_menu: Default::default(),
            pause_pad: Default::default(),
            desk: Default::default(),
            gold: crate::gold::Gold::new(false, omc_rules::z_zoom::ZOOM_ONE),
            camera_save_at: None,
            flyer: None,
            strings_seen: 0,
            watching: false,
            player_evo: false,
            full_cockpit: true,
            shown_transfer: None,
            left_race: false,
            leave_used: false,
            watched_over: false,
            mode_action: None,
            wheels_news: Default::default(),
            prompt: None,
            shot: None,
            overlay: Vec::new(),
            quit_requested: false,
            news: (false, false),
            mode: dev_mode,
            mode_hud: Default::default(),
            names_mode: None,
            banked: None,
            last_camera: ([0.0; 3], [0.0, 0.0, 1.0]),
            looks: Default::default(),
            mirror_tick: 0,
            tree_shown: None,
            lamp_clock_ms: 0.0,
            net: None,
            chat: None,
            net_results: None,
            net_test_leave: None,
        }
    }

    /// A race from the menus: its request, what it was built from, the catalogue, a tournament under way
    /// (`screens`; before `attach`).
    pub(crate) fn menu_race_from(&mut self, request: &omc_ui::bitmap::context::RaceRequest, built: crate::menu_race::Built, catalog: &omc_rules::catalog::Catalog, tournament: Option<omc_rules::tournament::Run>) {
        self.menu_flow = Some(MenuFlow { demo: request.demo, request: Some(request.clone()), ..Default::default() });
        self.watching = request.spectator;
        let catalog = std::rc::Rc::new(catalog.clone());
        {
            let mut d = self.desk.borrow_mut();
            d.request = Some(request.clone());
            d.catalog = Some(catalog.clone());
            d.tournament = tournament.filter(|_| request.tournament);
            d.entrants = built.entrants.iter().map(|e| (e.file.clone(), e.name.clone())).collect();
            d.player = built.player_slot.unwrap_or(0);
            d.tile_overlap = built.tile_overlap;
            d.spectator = request.spectator;
        }
        // The extension mode (race.js `extension`): its race starts with the drivers' names over the trucks, unless it
        // says otherwise; Time Attack's ghost is read from the player's data by track.
        self.mode = built.mode.as_ref().map(|(m, dress)| {
            let track = catalog.track(&request.track);
            let key = crate::race_mode::RaceMode::ghost_key_of(m, &request.track);
            let ghost = key.and_then(|k| crate::user_data::UserData::new(&crate::storage::config_dir()).read(&k)).and_then(|v| v.as_str().map(String::from));
            let driver = built.player_slot.and_then(|i| built.entrants.get(i)).map(|e| e.name.clone()).unwrap_or_default();
            crate::race_mode::RaceMode::new(
                m,
                dress.clone(),
                request.net.is_some(),
                (&request.track, track.map(|t| t.name.as_str()).unwrap_or(&request.track)),
                (&request.truck, &catalog.truck_name(&request.truck)),
                &driver,
                request.difficulty,
                ghost.as_deref(),
            )
        });
        self.names_mode = self.mode.as_ref().filter(|m| crate::race_mode::RaceMode::names_on(m.manifest, &self.shell.settings.extensions)).map(|_| omc_rules::names::NAMES_DRIVERS as u32);
        self.menu_race = Some(MenuRace { catalog, built });
    }

    /// The race plays an extension mode that does not keep the track's race (race.js `gameMode && !keepsRace`).
    fn own_race_mode(&self) -> bool {
        self.mode.as_ref().is_some_and(|m| !m.manifest.keeps_race)
    }

    /// The player left the race to the autopilot (Leave and watch): its row is shown, not counted.
    pub(crate) fn left_race(&self) -> bool {
        self.left_race
    }

    /// The whole race's replay, for the Winner's Circle's Instant Replay (race.js `context.lastReplay`).
    pub(crate) fn last_replay(&self) -> Option<crate::replay::ReplayFile> {
        // The game has no instant replay when more than one human raced (MONSTER_EXE_ANALYSIS.md 14.4).
        if self.net.as_ref().is_some_and(|n| n.humans() > 1) {
            return None;
        }
        let r = self.run.as_ref()?;
        let replay = crate::replay::take_replay(&r.sim, None).filter(|r| !r.records.is_empty())?;
        Some(crate::replay::ReplayFile {
            replay,
            slot_models: self.slot_models.clone(),
            names: self.names.clone(),
            extension: self.mode.as_ref().and_then(|m| m.dress.clone()),
            surface_boxes: Some(self.surface_boxes.clone()),
        })
    }

    fn save_settings(&self) {
        if let Err(e) = self.shell.storage.save_settings(&self.shell.settings) {
            eprintln!("{}: {e}", crate::product::NAME);
        }
    }

    /// A language or wording put to use during the race (Options from the pause menu): what keeps its own copy of the
    /// table takes the new one. The HUD, the pause menu and the panels read the shell's every frame.
    fn sync_strings(&mut self) {
        let generation = self.shell.strings_generation();
        if std::mem::replace(&mut self.strings_seen, generation) == generation {
            return;
        }
        let strings = self.shell.strings();
        if let Some(f) = self.flyer.as_mut() {
            f.set_strings((*strings).clone());
        }
        if let Some(r) = self.replay.as_mut() {
            r.set_strings(strings);
        }
    }

    fn t(&self, tag: &str) -> String {
        self.shell.strings().tr(tag)
    }

    /// The camera system the command line picks over the settings' (a menus race takes the flow's).
    fn camera_system_override(&self) -> Option<&str> {
        (self.menu_flow.is_some() || self.args.camera_system != "omtm2").then_some(self.args.camera_system.as_str())
    }

    /// The `camera` console command (OMC only, user 2026-12-10), its settings already stored: a view now, the race's
    /// camera following the options as the Options give them at the next race, or all of it back to the defaults.
    fn camera_request(&mut self, r: crate::race_console::CameraRequest) {
        use crate::race_console::CameraRequest as C;
        let rig = crate::race_settings::rig_settings(&self.shell.settings, self.camera_system_override());
        match r {
            C::View(v) => self.rig.view = v,
            C::Options => {
                self.rig.look.options = rig.look;
                self.rig.settings = rig;
            }
            C::Reset => {
                let (target, s) = (self.rig.target, &self.shell.settings);
                self.rig = CameraRig::new(rig, None);
                self.rig.keep(crate::race_settings::kept_by_view(&s.camera_tilt), &crate::race_settings::kept_by_view(&s.camera_zoom));
                self.rig.keep_turns(crate::race_settings::kept_by_view(&s.camera_turn));
                self.rig.target = target;
                self.shell.settings.view = self.rig.view;
                self.save_settings();
            }
        }
        if matches!(r, C::View(_) | C::Reset) {
            let watched = self.truck_name_of(self.rig.target);
            let name = self.rig.display_name(&self.shell.strings());
            self.caption_show(format!("{name} of {watched}"), 2.0);
        }
    }

    /// The settings the race reads at its start (race.js's `context.settings` at mount; `race_settings`). A command
    /// line option overrides its setting for a dev run.
    fn apply_settings(&mut self) {
        let s = &self.shell.settings;
        self.keyboard = KeyboardInput::new(Some(&s.bindings));
        let camera = self.camera_system_override();
        let saved_view = self.args.view.or(Some(s.view));
        let (target, view) = (self.rig.target, self.rig.view);
        self.rig = CameraRig::new(crate::race_settings::rig_settings(s, camera), saved_view);
        // Each view's tilt and wheel zoom from the last races (race.js `keptTilt`, `createCameraLook`'s `saved`).
        self.rig.keep(crate::race_settings::kept_by_view(&s.camera_tilt), &crate::race_settings::kept_by_view(&s.camera_zoom));
        // And each view's turn round the truck (View Left, View Right; OMC, docs/OPENMTM2_BUGS.md).
        self.rig.keep_turns(crate::race_settings::kept_by_view(&s.camera_turn));
        self.rig.target = target;
        // An Evolution vehicle's Hood view (OMC only, user 2026-12-14).
        let eyes = self.slot_models.iter().map(|&m| self.hood_eyes.get(m).copied().flatten()).collect();
        self.rig.set_hood_eyes(eyes, saved_view);
        if self.args.view.is_none() && view != self.rig.view && self.menu_flow.as_ref().is_some_and(|f| f.demo) {
            self.rig.view = view;
        }
        self.pad_settings = crate::race_settings::PadSettings::of(s);
        self.gold = crate::gold::Gold::new(s.z_mode_cameras, s.z_mode_zoom);
        let spectator = self.desk.borrow().spectator;
        // An extension race ends as a Rumble does, all at once; one played on the track's race ends as that race does.
        let summit = self.menu_flow.as_ref().and_then(|f| f.request.as_ref()).is_some_and(|r| r.mode == "summit") || self.own_race_mode();
        self.race_end = RaceEnd::new(summit, spectator, Vec::new());
        let can_leave = self.can_leave();
        if spectator || can_leave || self.fly_by() {
            let o = omc_rules::fly_controller::FlyControllerOptions {
                course: self.straights.clone(),
                scheme: s.fly_controls,
                base_fov: omc_rules::cameras::fov_base(Some(s.chase_fov)),
                world_ft: self.world_ft,
                strings: (*self.shell.strings()).clone(),
                ..Default::default()
            };
            self.flyer = Some(omc_rules::fly_controller::FlyController::new(o));
        }
        // A fly-by flies from the start, behind the course's first point (`fly-by.js`).
        if self.fly_by() {
            let terrain = self.terrain.as_ref();
            let height = |x: f64, z: f64| terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
            let (pos, yaw) = crate::fly_by::start_pose(&self.straights, self.world_ft, &height);
            if let Some(f) = self.flyer.as_mut() {
                f.place(pos, Some(yaw), Some(-0.12));
                f.set_enabled(true);
            }
        }
    }

    /// A race message (race.js `flash`, `say`): to a single-player race's chat box as a notice when it has one
    /// (Options, Advanced, OMTM2: Chat box in single player; `soloChat.notice`), else in the caption bar.
    fn flash(&mut self, text: String) {
        self.flash_for(text, 3.0);
    }

    /// As `flash`, for `seconds` in the caption bar (race.js `flash(text, now, seconds)`, `say(text, seconds)`).
    fn flash_for(&mut self, text: String, seconds: f64) {
        race_message(&mut self.chat, &mut self.caption, &self.shell.settings, text, seconds);
    }

    /// The caption bar whatever the chat box (race.js `caption.show`): the view's name, the moment's feedback, not the
    /// race's news.
    fn caption_show(&mut self, text: String, seconds: f64) {
        self.caption = Some((text, Instant::now(), seconds));
    }

    /// Truck `i`'s name (race.js `truckName(entrants[i].file)`), as the view's caption names it.
    fn truck_name_of(&self, i: usize) -> String {
        self.race_hud.race.truck_names.get(i).filter(|n| !n.is_empty()).or(self.names.get(i)).cloned().unwrap_or_default()
    }

    fn toggle_fullscreen(&self) {
        if let Some(r) = &self.run {
            let next = if r.window.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) };
            r.window.set_fullscreen(next);
        }
    }

    fn set_paused(&mut self, on: bool) {
        if self.paused == on {
            return;
        }
        self.paused = on;
        self.pause_menu.reset();
        // A network race does not stop for anyone: the menu opens over the running race (race.js `setPaused`).
        if self.net.is_some() {
            return;
        }
        self.audio.set_paused(on);
        if let (Some(r), false) = (&self.run, self.fly_by()) {
            r.sim.send(SimCommand::Pause(on));
        }
        if let Some(f) = self.flyer.as_mut() {
            f.release();
        }
        if on {
            self.pads.rumble(omc_rules::input::gamepad::RumbleSend::Stop);
        }
    }

    fn on_key(&mut self, code: KeyCode, pressed: bool, repeat: bool, event_loop: &ActiveEventLoop) {
        self.on_key_named(key_code_name(code), pressed, repeat, event_loop);
    }

    /// A key by its `KeyboardEvent.code` name: the keyboard's, or one the gamepad presses for its action
    /// (ui/gamepad-nav.js `pressKey`).
    fn on_key_named(&mut self, name: String, pressed: bool, repeat: bool, event_loop: &ActiveEventLoop) {
        let combination = self.modifiers.control_key() || self.modifiers.alt_key() || self.modifiers.super_key();
        let chord = self.modifiers.control_key() || self.modifiers.alt_key();
        if !pressed {
            self.keyboard.key_up(&name);
            self.gold.key_up(&name, self.modifiers.shift_key());
            if let Some(f) = self.flyer.as_mut() {
                f.key_up(&name);
            }
            if let Some(v) = self.replay.as_mut() {
                v.key_up(&name);
            }
            return;
        }
        // The desktop's own: quit (Cmd+Q, Alt+F4), full screen (F11, Alt+Enter).
        if (self.modifiers.super_key() && name == "KeyQ") || (self.modifiers.alt_key() && name == "F4") {
            event_loop.exit();
            return;
        }
        if !repeat && (name == "F11" || (self.modifiers.alt_key() && name == "Enter")) {
            self.toggle_fullscreen();
            return;
        }
        // GOLD's prompt for a track (Ctrl+L) has the keys while it is up (egui's text field).
        if self.prompt.is_some() {
            if name == "Escape" {
                self.prompt = None;
            }
            return;
        }
        if self.audio.key(name == "Escape") {
            return;
        }
        // A demo ends at any key (race.js `leaveDemo`).
        if let Some(flow) = self.menu_flow.as_mut() {
            if flow.demo {
                flow.left = true;
                return;
            }
        }
        let shift = self.modifiers.shift_key();
        let b = self.keyboard.bindings().clone();
        // The instant replay takes the keys while it is up.
        let key = crate::replay::ReplayKey { code: &name, shift, repeat, combination, camera: b.is("camera", &name), names: b.is("names", &name), fps: b.is("fps", &name) };
        if self.replay_key(key, event_loop) {
            return;
        }
        // Paused, the keys work the pause menu; the Pause key (Escape, P) resumes.
        if self.paused {
            if b.is("pause", &name) && !repeat {
                self.set_paused(false);
            } else if !repeat {
                let buttons = self.pause_buttons();
                if let Some(a) = self.pause_menu.key(&name, &buttons) {
                    self.pause_action(a);
                }
            }
            return;
        }
        // The chat box has the keys while it is open; the Chat key opens it on everyone (ui/race-chat.js).
        if self.chat.as_ref().is_some_and(|c| c.typing) {
            return;
        }
        // A single-player race's box too (race.js `netChat = soloChat ?? ...`).
        if let Some(chat) = self.chat.as_mut() {
            if b.is("chat", &name) && !repeat && !combination {
                let net = self.net.as_ref().map(|n| n.net.clone());
                chat.open("all", net.as_ref().map(|n| n.borrow()).as_deref(), &self.shell.settings);
                return;
            }
        }
        // GOLD mode's keys (ui/gold-mode.js), its own listener beside the race's; no GOLD in a network race.
        let weather = self.weather;
        let mask = self.desk.borrow().weather_mask;
        let gold = match self.run.as_ref().filter(|_| self.net.is_none()) {
            Some(r) => {
                let sim = &r.sim;
                let mut ask = |c: Command| sim.ask(c);
                self.gold.key_down(&name, repeat, chord, shift, (weather, mask), &b, &mut ask)
            }
            None => Default::default(),
        };
        if let Some(f) = gold.flash.clone() {
            self.flash(f);
        }
        self.gold_acts(gold.acts);
        // With GOLD on, Ctrl+W may bring a weather that lights the lamps: its pipelines start building now.
        if self.gold.gold {
            if let Some(r) = self.run.as_mut() {
                r.renderer.prepare_weather_change();
            }
        }
        if gold.taken {
            return;
        }
        // The free camera of a watched race (ui/fly-controller.js) takes its keys while it flies.
        if let Some(f) = self.flyer.as_mut().filter(|f| f.enabled()) {
            use omc_rules::fly_controller::FlyKeyOutcome;
            match f.key_down(&name, repeat, combination) {
                FlyKeyOutcome::Scheme(scheme, c) => {
                    self.shell.settings.fly_controls = scheme;
                    self.save_settings();
                    self.flash_for(c.text, c.seconds);
                    return;
                }
                FlyKeyOutcome::Following(c) => {
                    self.flash_for(c.text, c.seconds);
                    return;
                }
                FlyKeyOutcome::Held | FlyKeyOutcome::ListToggled | FlyKeyOutcome::ListKey => return,
                FlyKeyOutcome::Ignored => {}
            }
        }
        self.keyboard.key_down(&name, repeat, combination);
        if repeat {
            if b.is("pause", &name) {
                self.set_paused(true);
            }
            return;
        }
        if b.is("recenterCamera", &name) && !combination {
            self.rig.recenter_camera();
            return;
        }
        if !combination && (b.is("viewForward", &name) || b.is("viewBackward", &name)) {
            self.rig.press_direction(b.is("viewBackward", &name));
            return;
        }
        // A watched race: B the free camera, Left and Right the truck watched (not in GOLD's slew mode).
        if self.watching && !combination {
            if name == "KeyB" && self.flyer.is_some() {
                let on = !self.flyer.as_ref().is_some_and(|f| f.enabled());
                self.set_flying(on);
                return;
            }
            if (name == "ArrowRight" || name == "ArrowLeft") && !self.gold.slew && !self.flyer.as_ref().is_some_and(|f| f.enabled()) {
                self.watch_truck(self.rig.target as i64 + if name == "ArrowRight" { 1 } else { -1 });
                return;
            }
        }
        if combination {
            return;
        }
        // The game's Camera key (K): the camera to the truck before, or with Shift the next one, in any view but the
        // cockpit (MONSTER_EXE_ANALYSIS.md 11).
        if b.is("nextTruck", &name) && self.rig.view != 0 {
            if self.watching {
                self.watch_truck(self.rig.target as i64 + if shift { 1 } else { -1 });
            } else {
                self.rig.step_truck(if shift { 1 } else { -1 }, self.truck_count);
                // The caption bar even with the chat box's log (race.js `stepCameraTruck`).
                let name = format!("{} of {}", self.rig.display_name(&self.shell.strings()), self.truck_name_of(self.rig.target));
                self.caption_show(name, 2.0);
            }
        }
        let player = self.run.as_ref().and_then(|r| r.frame.trucks.first()).map(|t| t.current.pos).unwrap_or_default();
        let finishing = self.finish_sent;
        if b.is("horn", &name) {
            self.audio.horn(player);
            if let Some(n) = self.net.as_mut() {
                n.send_local(omc_net::net_race::LocalEvent::Horn, finishing);
            }
        }
        if b.is("yeehaw", &name) {
            self.audio.yeehaw(player);
            if let Some(n) = self.net.as_mut() {
                n.send_local(omc_net::net_race::LocalEvent::Yeehaw, finishing);
            }
        }
        let shortcut = if self.gold.claims(&name, chord) { None } else { self.rig.shortcut(&name, combination) };
        if b.is("camera", &name) || shortcut.is_some() {
            self.rig.next_view(shortcut, shift);
            // The view is kept for the next races (race.js `nextView`).
            self.shell.settings.view = self.rig.view;
            self.save_settings();
            // "Chase Far of Bear Foot": the view's name and the truck being watched (0x52d180). The view's name is the
            // moment's feedback, not the race's news: the caption bar, even with the chat box's log (race.js `nextView`).
            let watched = self.truck_name_of(self.rig.target);
            self.caption_show(format!("{} of {watched}", self.rig.display_name(&self.shell.strings())), 2.0);
        }
        if b.is("pause", &name) {
            self.set_paused(true);
        }
        // The Dashboard, Timing display and FPS counter keys, kept for the next races.
        // In the cockpit the Dashboard key goes round three states: the cockpit; no cockpit with the gauges of the
        // other views; no cockpit and no gauges (race.js; the 2D cockpit stands for MTM2's dashboard).
        if b.is("dashboard", &name) {
            if self.rig.view == 0 {
                // Without MTM2's dashboard it goes between the gauges and nothing (race.js `fullCockpit`).
                let next = if self.full_cockpit { (cockpit_mode(&self.shell.settings) + 1) % 3 } else if self.dash_mode() == 1 { 2 } else { 1 };
                self.shell.settings.extra.insert("cockpitMode".into(), next.into());
            } else {
                self.shell.settings.dashboard = !self.shell.settings.dashboard;
            }
            self.save_settings();
        }
        // The Names key: nothing, the trucks' names, the drivers', both (game/names.js).
        if b.is("names", &name) && !repeat {
            let now = self.names_mode.take().unwrap_or(self.shell.settings.names);
            self.shell.settings.names = omc_rules::names::next_names_mode(now.min(3) as u8) as u32;
            self.save_settings();
        }
        // The Map key cycles the map's modes; the zoom keys step the OpenMTM2 map's zoom (the classic map's scale is
        // the game's).
        if b.is("map", &name) && !repeat {
            let st = &mut self.shell.settings;
            match st.map_style {
                omc_rules::settings::MapStyle::Classic => st.minimap = omc_rules::hud::course_map::next_map_mode(st.minimap),
                omc_rules::settings::MapStyle::Openmtm2 => st.open_map_mode = omc_rules::hud::course_map::next_open_map_mode(st.open_map_mode),
            }
            self.save_settings();
        }
        let zoom_in = b.is("mapZoomIn", &name);
        if (zoom_in || b.is("mapZoomOut", &name)) && !repeat && self.shell.settings.map_style == omc_rules::settings::MapStyle::Openmtm2 {
            let st = &mut self.shell.settings;
            st.open_map_zoom = omc_rules::hud::course_map::step_open_map_zoom(st.open_map_zoom, if zoom_in { 1 } else { -1 });
            self.save_settings();
        }
        // A held key toggles once (race.js `!e.repeat`): the auto-repeat flipped these on and off, and the finder could
        // end up off and saved so.
        if b.is("hud", &name) && !repeat {
            self.shell.settings.timing_hud = !self.shell.settings.timing_hud;
            self.save_settings();
        }
        if b.is("fps", &name) && !repeat {
            self.shell.settings.fps_counter = !self.shell.settings.fps_counter;
            let on = self.shell.settings.fps_counter;
            if let Some(ui) = self.shell.ui.as_mut() {
                ui.fps.set_visible(on);
            }
            self.save_settings();
        }
        if b.is("finder", &name) && !repeat {
            self.shell.settings.finder = !self.shell.settings.finder;
            self.save_settings();
        }
        // The Crash Damage key (race.js): GOLD's Z mode keeps X for itself.
        let z_mode_x = self.gold.z_mode && name == "KeyX";
        let damage_key = self.mode.as_ref().is_some_and(|m| m.manifest.damage_key.is_some());
        let wheels_mine = self.run.as_ref().and_then(|r| r.frame.wheels.as_ref()).and_then(|w| w.get("trucks")).and_then(|t| t.get(0)).cloned();
        let wheels_on = self.run.as_ref().is_some_and(|r| r.frame.wheels.is_some());
        if b.is("crashDamage", &name) && !z_mode_x && damage_key {
            // The mode's own use of the key (Combat: repair with the credits).
            let state = self.run.as_ref().and_then(|r| r.frame.race.as_ref()).and_then(|r| r.extension.as_ref());
            let (action, message) = if repeat { (None, None) } else { omc_rules::extensions::race_loader::extension_key_action(state, 0) };
            if let Some(m) = message {
                self.flash_for(self.t(m), 2.0);
            }
            if let Some(a) = action {
                self.mode_action = Some(a.into());
            }
        } else if b.is("crashDamage", &name) && !z_mode_x && wheels_on && repeat {
        } else if b.is("crashDamage", &name) && !z_mode_x && wheels_on {
            // Wheels damage: the key calls the pit crew (the Crash Damage switch stays in Options).
            use omc_rules::extensions::loose_wheels::{TEXT_NOTHING, TEXT_PIT};
            let pit = wheels_mine.as_ref().and_then(|m| m.get("pit")).and_then(serde_json::Value::as_f64);
            let whole = wheels_mine.as_ref().is_some_and(|m| {
                let worn = m.get("wheels").and_then(serde_json::Value::as_array).is_some_and(|w| w.iter().any(|x| x.as_f64().unwrap_or(0.0) < 1.0));
                let axle = m.get("axles").and_then(serde_json::Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_bool() == Some(true)));
                !worn && !axle
            });
            if wheels_mine.is_some() && (pit.is_some() || whole) {
                let text = if pit.is_some() { TEXT_PIT } else { TEXT_NOTHING };
                let secs = format!("{}", pit.unwrap_or(0.0).ceil() as i64);
                self.flash_for(self.shell.strings().t(text, &[&secs]), 2.0);
            } else {
                self.mode_action = Some("pit".into());
            }
        } else if b.is("crashDamage", &name) && !z_mode_x {
            if !self.crash_physics {
                self.flash(self.t("No crash damage in Monster Truck Madness 1 physics"));
            } else {
                let on = !self.shell.settings.crash_damage;
                self.shell.settings.crash_damage = on;
                self.save_settings();
                if let Some(run) = &self.run {
                    run.sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::Enable(on)));
                }
                self.flash(self.t(omc_rules::crash_damage::crash_damage_message(on, self.truck_count)));
            }
        }
        // The Headlights key (L): the player's lamps; every other truck keeps what the weather gave it.
        if b.is("headlights", &name) && !repeat {
            if let Some(l) = self.lamps.first_mut() {
                *l = omc_rules::truck_lights::toggle_lamps(*l);
                let lamps = u32::from(*l);
                if let Some(n) = self.net.as_mut() {
                    n.send_local(omc_net::net_race::LocalEvent::Lights { lamps }, self.finish_sent);
                }
            }
        }
        if b.is("toggleMirror", &name) && !repeat {
            self.toggle_rearview_mirror();
        }
        // The Drag beam lines key (I): the strip's lines on the ground, kept for the next races.
        if b.is("dragBeams", &name) && !repeat && self.looks_has_beams() {
            let on = !self.shell.settings.drag_beams;
            self.shell.settings.drag_beams = on;
            self.save_settings();
            // The caption bar, as race.js's Drag beam lines key shows it (`caption.show`).
            self.caption_show(self.t(if on { "Drag beam lines on" } else { "Drag beam lines off" }), 2.0);
        }
    }

    /// The mirror is independent of the View Forward binding.
    fn toggle_rearview_mirror(&mut self) {
        let turn = self.rig.cockpit_panel_turn();
        if omc_rules::hud::cockpit::view_forward_switches_mirror(self.rig.view, self.dash_mode(), turn, false) {
            self.shell.settings.mirror_on = !self.shell.settings.mirror_on;
            self.save_settings();
        }
    }

    /// The race draws the drag strip's lines (a drag race: race.js `dragBeams`).
    fn looks_has_beams(&self) -> bool {
        self.looks.drag_beams
    }

    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let filtered = self.race.as_ref().ok_or("the race has started")?.filtered;
        let clock = Instant::now();
        // The race's own pipelines in place of the game's picture's (`RenderOptions::first`): nothing else in this run
        // draws with those.
        let first = |window: &Window, adapter: &str| self.race_visuals(self.shell.settings.clone(), window, adapter, filtered).1;
        let (window, renderer) = open_window(&self.args, event_loop, filtered, self.shell.settings.pipeline_cache, self.shell.settings.rt_shadows || self.shell.settings.rt_vehicle_lights, Some(&first))?;
        self.load_times.stages.push(("window and GPU", clock.elapsed().as_secs_f64() * 1e3));
        self.attach(window, renderer)
    }

    /// The settings as the race is drawn with them and its switches: Auto picked for this machine, a stored preset's
    /// switches written (race.js `applyGraphics`), the dev check of Rain puddles (`--puddles`) over the preset.
    fn race_visuals(&self, mut settings: omc_rules::settings::Settings, window: &Window, adapter: &str, filtered: bool) -> (omc_rules::settings::Settings, omc_render::RenderVisuals) {
        self.args.override_graphics(&mut settings);
        omc_rules::graphics::apply_graphics(&mut settings, &crate::panels::graphics_hardware(window, adapter));
        settings.rain_puddles |= self.args.puddles;
        let visuals = omc_render::RenderVisuals::from_settings(&settings, filtered).in_weather(self.weather).with_backdrops(self.args.backdrops);
        (settings, visuals)
    }

    /// The race in a window that is already open (the menus', `screens`): its track loaded, its session started.
    pub(crate) fn attach(&mut self, window: Arc<Window>, mut renderer: Renderer) -> Result<(), String> {
        let mut race = self.race.take().ok_or("the race has started")?;
        self.apply_settings();
        let inner = window.inner_size();
        let clock = Instant::now();
        // Auto picks again for this machine as the race or the replay starts, and a stored preset writes its own
        // switches (race.js, replay.js, fly-by.js `applyGraphics`), before the track is drawn with them.
        let taken = std::mem::take(&mut self.shell.settings);
        let (settings, visuals) = self.race_visuals(taken, &window, renderer.adapter_name(), race.filtered);
        self.shell.settings = settings;
        // The ground's weather from the race's start: in Snow part of the snow is down already (ground-surface.js `set`).
        self.ground_clock = omc_render::ground::GroundClock::new(visuals.on.puddles, visuals.on.snow);
        self.ground_clock.set(self.weather, true);
        // Where the fog lies (render/scenery.js `buildFogFloor`), with "Volumetric weather": over the drawn ground.
        if visuals.weather_level > 0 {
            let (terrain, ground) = (race.terrain.as_ref(), race.ground.clone());
            let height = |x: f64, z: f64| match &ground {
                Some(g) => g.ground_at(x, z),
                None => terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
            };
            race.scene.weather.fog_floor = crate::weather_art::fog_floor(&height, &race.straights, race.world_ft);
        }
        // The backdrop is drawn this race (the far world dissolves into it with the volume).
        race.scene.weather.backdrops = self.args.backdrops;
        self.lightning = omc_rules::lightning::Lightning::new((self.weather_random)());
        // Hockey's goals and Soccer's posts in the teams' colours (party-scene.js `tintObjects`), before they are drawn.
        // A replay of a mode's race draws its dressing again (`replay.extension`).
        let dress = self.mode.as_ref().and_then(|m| m.dress.as_ref()).or(race.mode_dress.as_ref());
        // Hockey's boards and rails as the track's own models, lit, shadowed and casting (party-scene.js).
        let dressing = omc_render::extensions::party_scene::dress_extension(dress);
        omc_render::extensions::party_scene::tint_objects(&mut race.scene, &dressing.tints);
        race.scene.objects.extend(omc_render::extensions::party_scene::board_models(&dressing));
        renderer.load_track(&race.scene, &race.trucks, &visuals);
        // What is wholly behind something else is left out of the race camera's picture (race.js `createOcclusion`,
        // Options' "Skip hidden scenery").
        renderer.load_occlusion(self.shell.settings.occlusion_culling);
        // "Rich particles" (race_effects, render/scenery.js `particles`): made as the race loads, while the switch is on.
        let fx_on = visuals.on.particles && !self.fly_by();
        renderer.load_particles(fx_on, race.effects.tread.as_ref().map(|(t, side)| (t.as_slice(), *side)));
        // Without it, the game's own puffs, tracks, sparks and drops (render/tire-effects.js without `rich`).
        let classic_on = !visuals.on.particles && !self.fly_by();
        // The puddle map is the rich effects' alone (a wheel in a puddle), kept once.
        let puddles = race.effects.puddles.take().filter(|_| fx_on);
        renderer.load_classic_effects(classic_on, Some(&crate::classic_effects::art_of(&race.effects, self.shell.settings.grey_dust)));
        self.classic = renderer.classic_layers().map(|layers| crate::classic_effects::ClassicEffects::new(race.effects.clone(), layers, self.truck_count, self.weather, 0x6a09_e667_f3bc_c909));
        // 4x4 Evolution's tire debris or MTM1's particles (race.js `createEvoParticles`, `createMtm1Particles`), not in a
        // fly-by. Their colour is the ground's texel: the atlas is taken from the scene once uploaded, not copied.
        let (evo_on, mtm1_on) = crate::tire_debris::wanted(&self.shell.settings, race.effects.evo_track);
        let (evo_on, mtm1_on) = (evo_on && !self.fly_by(), mtm1_on && !self.fly_by());
        renderer.load_tire_debris(evo_on, mtm1_on);
        // The extension scene (race.js `createExtensionScene`), its pipelines only for what the mode draws.
        {
            let dress = self.mode.as_ref().and_then(|m| m.dress.clone()).or(race.mode_dress.clone());
            let time_attack = self.mode.as_ref().is_some_and(|m| m.manifest.id == "time-attack");
            // Wheels damage draws its loose wheels and stubs as Combat does (`{ looseWheels: !!looseWheels }`).
            let loose_wheels = race.session.mutator().is_some();
            self.race_scene = crate::race_scene::RaceScene::load(&mut renderer, dress.as_ref(), loose_wheels, time_attack);
        }
        self.debris = (evo_on || mtm1_on).then(|| {
            let tiles = race.scene.ground_tiles.as_ref();
            let rgba = race.scene.ground_art.and_then(|a| race.scene.textures.arrays.get_mut(a.array as usize).and_then(|arr| arr.layers.get_mut(a.layer as usize))).map(std::mem::take);
            let art = match (rgba, tiles) {
                (Some(rgba), Some(t)) => Some(crate::tire_debris::GroundArt { rgba, layout: omc_rules::mtm1_particles::AtlasLayout { width: t.width, tile_side: t.tile_side, padding: t.padding, slots: t.slots }, clr: race.effects.clr.clone() }),
                _ => None,
            };
            crate::tire_debris::TireDebris::new(evo_on, mtm1_on, art, self.world_ft, race.effects.water_ft, race.effects.autumn, 0x3c6e_f372_fe94_f82b)
        });
        self.effects = fx_on.then(|| {
            let mut fx = crate::race_effects::RaceEffects::new(crate::race_effects::EffectsWorld { puddles, ..race.effects }, self.truck_count, self.weather, 0x9e37_79b9_7f4a_7c15);
            fx.drawn = race.ground.clone();
            fx
        });
        self.hits_seen = 0;
        // Every truck clean at the start, wet when it starts in the rain (not in a fly-by).
        self.grime = (self.shell.settings.truck_grime && !self.fly_by()).then(|| vec![omc_rules::truck_grime::start(self.weather); self.truck_count]);
        // A spectator has no truck of their own (race.js `entrants.find((e) => e.player)`).
        self.player_evo = !self.watching && race.session.evo_vehicle(0);
        self.full_cockpit = !(race.session.evo_vehicle(0) || race.session.cpr_vehicle(0));
        self.shown_transfer = None;
        self.evo = race.evo.take();
        self.collision_boxes = std::mem::take(&mut race.collision_boxes);
        self.sight_boxes = std::mem::take(&mut race.sight_boxes);
        renderer.wait_idle();
        self.load_times.stages.push(("GPU upload", clock.elapsed().as_secs_f64() * 1e3));
        drop(race.scene);
        eprintln!("{}: {} on {}, {} present, {}x{} px", crate::product::NAME, self.name, renderer.adapter(), renderer.present_mode(), inner.width, inner.height);
        // The hitch log (`hitch_log`), not for the test runs and the benchmarks.
        if !self.args.hidden() && self.args.bench.is_none() {
            let s = &self.shell.settings;
            let header = || {
                format!(
                    "{} hitch log. {} {}, graphics {}, {} present, {}x{} px, V-sync {}, frame rate limit {}, graphics {:?}, look {:?}, anti-aliasing {:?}",
                    crate::product::watermark(),
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    renderer.adapter(),
                    renderer.present_mode(),
                    inner.width,
                    inner.height,
                    if s.vsync { "on" } else { "off" },
                    if s.fps_limit { format!("{} FPS", s.fps_limit_value) } else { "off".into() },
                    s.graphics,
                    s.look,
                    s.aa
                )
            };
            crate::hitch_log::race_started(header, &format!("{} ({} trucks)", self.name, self.truck_count));
        }
        // Crash damage (game/crash-damage.js): Options' switch, never under the 1996 game's physics.
        self.crash_physics = race.session.world.rules.crash_damage;
        self.truck_models = race.trucks;
        self.looks = race.looks;
        self.tree_shown = None;
        self.lamp_clock_ms = 0.0;
        self.body_dents = Default::default();
        self.wheels_news = Default::default();
        self.lamps = vec![omc_rules::truck_lights::lamps_at_start(omc_rules::truck_lights::weather_lamps(self.weather)); self.truck_count];
        let sim = sim_thread::spawn(race.session);
        // A mode that owns the Crash Damage key (Combat) has damage always on (race.js `createCrashDamage`'s `enabled`).
        let damage_key = self.mode.as_ref().is_some_and(|m| m.manifest.damage_key.is_some());
        sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::Enable((damage_key || self.shell.settings.crash_damage) && self.crash_physics)));
        // Every truck dented in every zone, for the test runs' pictures (`OMC_SHOT_DAMAGE`, with --bench and --shot).
        if self.args.bench.is_some() && std::env::var_os("OMC_SHOT_DAMAGE").is_some() {
            let all = (1..=12).fold(0u32, |c, z| c | (3 << (2 * z)));
            sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::Adopt(vec![all; self.truck_count])));
        }
        if self.args.autopilot {
            // The harness's drive: the full autopilot from before the lights (tools/perf-race.mjs).
            sim.send(SimCommand::Command(Command::Autopilot(Some(2))));
        }
        if self.args.bench.is_some() {
            self.bench = Some(Bench::default());
        }
        crate::replay::start_recording(&sim, &self.replay_setup);
        self.audio.attach(race.sound, &self.shell.settings, self.args.hidden() || self.args.bench.is_some(), self.menu_flow.is_none(), &sim);
        if self.shell.ui.is_none() {
            self.shell.attach(&window, &renderer);
        }
        // A loaded race: every truck back where it was, with its laps and times (race.js `restoreRace`).
        if let Some((saved, damage)) = self.resume.take() {
            sim.send(SimCommand::Command(Command::RestoreRace(crate::saved_races::to_sim(&saved))));
            // And their dents (race.js `crash.adopt` of `params.resume.damage`).
            sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::Adopt(damage)));
        }
        // The console's race commands (race.js `commands`), not in a demo.
        if self.fly_by() {
            // The fly-by's session never runs (`fly-by.js` steps no simulation).
            sim.send(SimCommand::Pause(true));
            crate::fly_by::register(&mut self.shell.console, &self.desk);
            self.update_desk_static();
            let scheme = self.shell.settings.fly_controls;
            self.desk.borrow_mut().fly_scheme = Some(scheme);
            // Live, as a race's: the camera's position the moment the console opens (`update_desk`).
            let desk = self.desk.clone();
            self.shell.console.set_live_banner(move || crate::fly_by::banner(&desk.borrow()));
            let help = omc_rules::input::fly_controls::fly_help(scheme);
            self.caption_show(format!("{}: {}. {}. {}", self.t("Fly-by"), scheme.label(), self.t(help), self.t("O: keys")), 6.0);
        } else if !self.menu_flow.as_ref().is_some_and(|f| f.demo || f.replay_only) {
            let spectator = self.watching;
            crate::race_console::register(&mut self.shell.console, &self.desk, spectator, sim.tx.clone());
            self.update_desk_static();
            // Worked out as the console first opens (race.js `banner: () => ...`), when the desk has the race's state.
            let desk = self.desk.clone();
            self.shell.console.set_live_banner(move || crate::race_console::banner(&desk.borrow()));
        }
        // A single-player race's chat box (Options, Advanced, OMTM2: Chat box in single player; race.js `soloChat`):
        // the announcer's text commentary and the race's messages go to it as a log, in place of the caption bar, and
        // the player may type lines only they see. Not in a network race (its own chat), the demo, a replay or the
        // fly-by (fly-by.js has its caption only).
        let net_race = self.request().is_some_and(|r| r.net.is_some());
        let demo = self.menu_flow.as_ref().is_some_and(|f| f.demo || f.replay_only) || self.request().is_some_and(|r| r.demo);
        self.chat = (!net_race && !demo && !self.fly_by() && omc_rules::options_lists::solo_chat_on(&self.shell.settings))
            .then(|| crate::race_chat::RaceChat::local(self.names.first().filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| self.t("You"))));
        if self.watching {
            self.flash_for(self.t("Spectator mode. Left, Right: another truck. V: view. B: free camera"), 8.0);
        }
        let track_notices = std::mem::take(&mut race.track_notices);
        if !track_notices.is_empty() && !demo {
            let strings = self.shell.strings();
            let line = track_notices.iter().map(|n| n.say(&strings)).collect::<Vec<_>>().join(" ");
            self.flash_for(line, 8.0);
        }
        // OMC only: a truck drawn without some of its files says so (`load::truck_notices`).
        for n in std::mem::take(&mut race.notices) {
            self.flash_for(n, 8.0);
        }
        self.run = Some(Running { window, renderer, sim, frame: SimFrame::default() });
        self.open_replay_file();
        Ok(())
    }

    /// The window back from a race the menus started; the session stopped.
    pub(crate) fn detach(&mut self) -> Option<(Arc<Window>, Renderer)> {
        let mut r = self.run.take()?;
        // What the race's keys changed (the view, the zoom held in Z mode, each view's tilt and wheel zoom) kept for the
        // next races.
        let _ = self.keep_camera(true);
        self.save_settings();
        crate::race_console::unregister(&mut self.shell.console);
        crate::fly_by::unregister(&mut self.shell.console);
        crate::net_console::unregister(&mut self.shell.console);
        self.chat = None;
        self.shell.console.set_banner(Some(format!("{}\nType help for commands", crate::product::watermark())));
        self.shell.console.set_open(false);
        self.audio.end();
        r.sim.stop();
        r.renderer.wait_idle();
        Some((r.window, r.renderer))
    }

    /// The race's results once it is over (the race end's, or Escape's).
    pub(crate) fn race_over(&self) -> Option<&omc_sim::session::RaceView> {
        if !self.finish_sent || self.audio.video_playing() {
            return None;
        }
        // A network race's results wait for the results barrier (race.js `exchangeResults`).
        if self.net.is_some() {
            return self.net_results.as_ref();
        }
        self.run.as_ref().and_then(|r| r.frame.results.as_ref())
    }

    /// The camera on a grid slot, in a view (the menus' race: the player's slot; a demo's RaceCam).
    pub(crate) fn watch(&mut self, slot: usize, view: Option<u32>) {
        self.rig.target = slot;
        if let Some(v) = view {
            self.rig.view = v;
        }
    }

    /// End the race now: the results so far (the pause menu's End race).
    fn end_race(&mut self) {
        if self.finish_sent {
            return;
        }
        self.set_paused(false);
        self.finish_sent = true;
        if let Some(r) = &self.run {
            r.sim.send(SimCommand::Finish);
        }
    }


    /// This frame's time and the last's, ms since launch (frame-limit.js `frameTime`). With V-sync on, the refresh the frame
    /// is drawn for (`refresh_time`, the display's interval asked of the monitor once a second); else the moment it began.
    fn frame_time(&mut self, began: Instant) -> (f64, Option<f64>) {
        let now_ms = (began - self.launched).as_secs_f64() * 1e3;
        let vsync = wanted_vsync(self.args.vsync, self.args.bench.is_some(), self.shell.settings.vsync);
        if vsync && self.refresh_ms.1.is_none_or(|t| began.duration_since(t).as_secs_f64() >= 1.0) {
            self.refresh_ms = (self.run.as_ref().and_then(|r| refresh_hz(&r.window)).filter(|hz| *hz > 0.0).map(|hz| 1000.0 / hz), Some(began));
        }
        let last = self.last_drawn_ms;
        let refresh = vsync.then_some(()).and(self.refresh_ms.0).zip(last).and_then(|(interval, last)| omc_rules::frame_limit::refresh_time(now_ms, last, interval));
        let ms = omc_rules::frame_limit::frame_time(refresh, last.unwrap_or(f64::NEG_INFINITY), now_ms);
        self.last_drawn_ms = Some(ms);
        (ms, last)
    }

    /// Custom Patch: FIFO presentation still supplies V-sync. Also pace rendering to the actual display refresh
    /// so a compositor or driver that lets submissions run ahead cannot leave the race running uncapped.
    fn pacing_interval_ms(&self) -> f64 {
        let hz = self.refresh_ms.0.map(|ms| 1000.0 / ms);
        display_limit_ms(&self.args, &self.shell.settings, hz)
    }

    /// One frame (race.js `loop`).
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let began = Instant::now();
        self.sync_strings();
        let gap_ms = self.last_frame_began.map_or(0.0, |t| (began - t).as_secs_f64() * 1e3);
        // Count real time, including waits and stalls, rather than snapped or clamped simulation time.
        self.counted_dt = gap_ms / 1000.0;
        // Apply the setting before the replay/video early returns as well as in a live race.
        if let Some(run) = self.run.as_mut() {
            run.renderer.set_vsync(wanted_vsync(self.args.vsync, self.args.bench.is_some(), self.shell.settings.vsync));
        }
        // The frame's time (frame-limit.js `frameTime`): with V-sync on, the display's refresh the frame is drawn for, not
        // the moment its code started, which moves a few ms with whatever ran before it while the pictures are still a
        // whole refresh apart. The race is drawn at it, and moved by it.
        let drawn = self.frame_time(began);
        let dt = drawn.1.map_or(0.0, |last| (drawn.0 - last) / 1e3).min(0.1);
        let drawn = self.launched + std::time::Duration::from_secs_f64(drawn.0.max(0.0) / 1e3);
        // The snow settles on the race's clock (ground-surface.js `update`), not while paused.
        self.ground_clock.update(if self.paused || self.frozen { 0.0 } else { dt });
        self.last_frame_began = Some(began);
        let first = *self.first_frame.get_or_insert(began);
        let since_first = (began - first).as_secs_f64();
        // The harness's weather change halfway through the settling (`OMC_SHOT_WEATHER=n`, with --bench only): GOLD's
        // Ctrl+W, for pictures and timings of a weather changed in a race.
        if let Some(w) = self.bench.as_ref().and(std::env::var("OMC_SHOT_WEATHER").ok()).and_then(|w| w.parse::<i32>().ok()) {
            if since_first >= self.args.settle / 2.0 && self.weather != w && !self.weather_shot {
                self.weather_shot = true;
                let t = Instant::now();
                self.set_weather(w);
                eprintln!("weather change: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
            }
        }
        if let (true, Some(run)) = (self.audio.video_playing(), self.run.as_mut()) {
            self.pads.update();
            let pad_down = self.pads.pad().is_some_and(|p| p.pressed.iter().any(|b| *b));
            if self.audio.video_frame(&mut run.renderer, pad_down, &run.sim) {
                return;
            }
        }
        // A network race goes on under everything (its link pumped, its trucks sent; race.js `netTick`).
        self.net_frame(event_loop);
        self.solo_chat_frame();
        if self.replay_frame(dt, (began - first).as_secs_f64(), event_loop) {
            return;
        }
        // The bench's timeline: settle, (freeze,) measure, report.
        let settle = self.args.settle;
        // A picture of the pause menu for the test runs (`OMC_SHOT_PAUSE`, with --bench and --shot).
        if self.bench.is_some() && !self.paused && since_first >= settle && std::env::var_os("OMC_SHOT_PAUSE").is_some() {
            self.set_paused(true);
        }
        if self.args.freeze && !self.frozen && self.bench.is_some() && since_first >= settle {
            self.frozen = true;
            if let Some(r) = &self.run {
                r.sim.send(SimCommand::Pause(true));
            }
        }

        // GOLD's per-frame work (FRAME's rate, Z mode's panel, the held zoom) and the free camera's list of keys.
        let (mut said, mut keep) = (None, None);
        let pad_zoom = self.pads.pad().filter(|_| self.pad_driving()).map_or(0.0, |p| self.gamepad.camera(Some(p), &self.pad_settings.bindings).zoom);
        self.gold.pad_zoom(pad_zoom);
        self.overlay = self.gold.frame(dt, self.counted_dt, &self.name, self.triangles_loaded, 0, &mut said, &mut keep);
        if let Some(f) = self.flyer.as_ref().filter(|f| f.enabled() && f.list_shown()) {
            self.overlay.push(f.list_title());
            self.overlay.extend(f.key_lines());
        }
        if let Some(text) = said {
            self.flash(text);
        }
        if let Some(z) = keep {
            self.shell.settings.z_mode_zoom = z;
        }
        let _ = self.keep_camera(false);
        let buttons = self.pause_buttons();
        self.update_desk();

        // Input: the keys, the pad, into the session.
        self.pads.update();
        self.pause_pad_frame(&buttons);
        let driving_pad = self.pad_driving();
        self.pad_race_keys(driving_pad, event_loop);
        let ps = &self.pad_settings;
        let pad = self.pads.pad().filter(|_| driving_pad);
        let pad_sample = self.gamepad.sample(pad, ps.pedals, &ps.bindings, ps.dead_zone);
        let camera_input = driving_pad && self.prompt.is_none() && !self.chat.as_ref().is_some_and(|c| c.typing);
        let pad_camera = self.gamepad.camera(pad.filter(|_| camera_input), &ps.bindings)
            .with_rotation(self.shell.settings.pad_camera_rotation);
        let pad_tilt = pad_camera.tilt;
        // The pad's camera buttons are sampled independently of the keyboard bindings.
        let camera_held = |id: &str| self.keyboard.held(id) || pad.is_some_and(|p| {
            omc_rules::input::pad_bindings::pad_held(&p.pressed, ps.bindings.buttons(id))
        });
        // The shared behavior checkboxes take effect immediately when Options is closed mid-race.
        self.rig.settings.momentary_cockpit_look_back = self.shell.settings.momentary_cockpit_look_back;
        self.rig.settings.momentary_external_look_back = self.shell.settings.momentary_external_look_back;
        let camera_keys = if camera_input {
            ViewKeys {
                race_direction_controls: true,
                view_left: camera_held("viewLeft"),
                view_right: camera_held("viewRight"),
                camera_up: camera_held("cameraUp"),
                camera_down: camera_held("cameraDown"),
                zoom_in: camera_held("zoomIn"),
                zoom_out: camera_held("zoomOut"),
                // GOLD's legacy zoom keys are only available in solo races. Outside Z-mode, Shift
                // is just an ordinary key and must not disable keyboard or gamepad camera tilt.
                legacy_zoom_shift: self.net.is_none() && self.gold.legacy_zoom_shift(
                    self.keyboard.is_down("ShiftLeft") || self.keyboard.is_down("ShiftRight"),
                ),
                look_forward: camera_held("viewForward"),
                look_back: camera_held("viewBackward"),
            }
        } else {
            // A blocked input (pause, chat, or other UI) also releases a temporary rear view.
            ViewKeys { race_direction_controls: true, ..Default::default() }
        };
        let held = self.keyboard.sample();
        let mut drive = drive_input(held, pad_sample, ps.steering);
        // The harness's rescues (`OMC_SHOT_HELI=n`, with --bench only): the helicopter key pressed n times through the
        // settling, the third bringing the pterodactyl, for pictures of the flights (heli-object.js).
        if let Some(n) = self.bench.as_ref().and(std::env::var("OMC_SHOT_HELI").ok()).and_then(|n| n.parse::<u32>().ok()) {
            let since = self.first_frame.map_or(0.0, |f| f.elapsed().as_secs_f64());
            let due = (1..=n).filter(|k| since >= self.args.settle * *k as f64 / (n as f64 + 1.0)).count() as u32;
            if due > self.heli_shots {
                self.heli_shots = due;
                drive.helicopter = true;
            }
        }
        // Out of the race in a mode whose players watch on (Combat): the race is watched from here on (the last frame's
        // race, as race.js reads `r.race` as it comes).
        let out = self.run.as_ref().and_then(|r| r.frame.race.as_ref()).is_some_and(|r| omc_rules::extensions::race_loader::extension_truck_out(r.extension.as_ref(), 0));
        let demo = self.menu_flow.as_ref().is_some_and(|f| f.demo);
        if out && !self.watching && !demo && self.mode.as_ref().is_some_and(|m| m.manifest.watch_when_out) {
            self.start_watching();
        }
        let k = drive.keys;
        let slew = self.gold.slew_input(self.rig.target);
        let mode_action = self.mode_action.take();
        // The cockpit view's state this frame (race.js `dashMode`).
        let dash_mode = self.dash_mode();
        let run = self.run.as_mut().expect("running");
        // Whether this frame's controls went to the session's thread, which wakes it to step.
        let woke = !self.frozen && !self.menu_flow.as_ref().is_some_and(|f| f.fly_by);
        if self.menu_flow.as_ref().is_some_and(|f| f.fly_by) {
            // A fly-by drives nothing.
        } else if self.watching && !self.frozen {
            // Spectator mode: nobody drives, so no key or stick reaches a truck (race.js `sampleInput`).
            run.sim.send(SimCommand::Input(StepInput { keys: Some(Keys::default()), slew, mode_action, ..Default::default() }));
        } else if !self.frozen {
            run.sim.send(SimCommand::Input(StepInput {
                keys: Some(Keys {
                    accelerate: k.accelerate,
                    brake: k.brake,
                    left: k.left,
                    right: k.right,
                    shift_up: k.shift_up,
                    shift_down: k.shift_down,
                    drive_mode: k.drive_mode,
                    auto_stage: k.auto_stage,
                    handbrake: k.handbrake,
                }),
                joystick: drive.joystick,
                joystick_handbrake: drive.joystick_handbrake,
                helicopter: drive.helicopter,
                slew,
                mode_action,
            }));
        }

        // The newest tick.
        let mut fresh = false;
        let mut sim_wait_ms = 0.0;
        if !self.frozen {
            let (f, new) = run.sim.frames.read();
            if new {
                run.frame.clone_from(f);
                fresh = true;
            }
            // A step boundary passed since the newest tick (the thread's timed wake came late: up to the timer's
            // resolution, 15.6 ms on Windows by default). The controls just sent woke the thread, which is taking the
            // step now; its tick is waited for, briefly, unless the thread has stopped publishing (paused, the finish's
            // run). OMC's own: OpenMTM2's frame draws the answer to the frame before, OMC's the tick of this one, so a
            // tick not waited for is a frame old. A tick still late is carried on (`draw_alpha` below).
            if woke && !self.paused {
                let late = |f: &SimFrame| f.at.is_some_and(|at| drawn > at && (drawn - at).as_secs_f64() < 2.0 * STEP && f.alpha + (drawn - at).as_secs_f64() / STEP > 1.0);
                let wait_began = Instant::now();
                let deadline = wait_began + std::time::Duration::from_millis(SIM_WAIT_MS);
                while late(&run.frame) && Instant::now() < deadline {
                    std::thread::yield_now();
                    let (f, new) = run.sim.frames.read();
                    if new {
                        run.frame.clone_from(f);
                        fresh = true;
                    }
                }
                sim_wait_ms = wait_began.elapsed().as_secs_f64() * 1e3;
            }
        }
        let frame = &run.frame;
        if self.bodies_lent && self.replay.is_none() {
            self.bodies_lent = false;
            let renderer = &mut run.renderer;
            self.body_dents.reupload(|i, model, body| renderer.set_truck_body(i, model, body));
        }
        if fresh {
            // The dents the session's contacts made (truck-object.js `dents`).
            let renderer = &mut run.renderer;
            self.body_dents.update(&frame.damage, &self.slot_models, &self.truck_models, &self.looks.truck_lamps, |i, model, body| renderer.set_truck_body(i, model, body));
            if let Some(b) = self.bench.as_mut() {
                if since_first >= settle {
                    b.sim(frame.busy_ms_total, frame.ticks, frame.steps);
                }
            }
            // The rumble from what the player's truck felt (race.js, game/input/rumble.js).
            // Not while paused, in a demo, watching, under Full Autopilot, or with Gamepad rumble off (`rumbleOff`).
            let demo = self.menu_flow.as_ref().is_some_and(|f| f.demo);
            let rumble_on = self.pad_settings.rumble && !demo && !self.watching && !self.shell.settings.full_autopilot && driving_pad;
            if let (Some(s), Some(pad), true) = (&frame.player_sound, self.pads.pad(), rumble_on) {
                let sample = RumbleSample {
                    impact: s.impact,
                    collide: s.collide,
                    bottoming: s.bottoming,
                    hit_speed: s.hit.map(|h| h.force).unwrap_or(0.0),
                    tires: s.tires.iter().map(|t| RumbleTire { on_ground: t.on_ground, surface: t.surface as f64, force: t.force }).collect(),
                    vx: s.vx,
                    vz: s.forward,
                    rpm: s.rpm,
                };
                let can = pad.can_rumble;
                let motors = self.rumble.update(&sample, dt, self.pad_settings.rumble_strength, self.pad_settings.rumble_level);
                let send = self.gamepad.rumble(can, motors.strong, motors.weak, self.launched.elapsed().as_secs_f64() * 1e3);
                self.pads.rumble(send);
            }
            if std::env::var_os("OMC_DEBUG_RACE").is_some() && frame.seq.is_multiple_of(500) {
                if let Some(r) = &frame.race {
                    eprintln!("seq {} wall {:.2} t {:.2} steps {} countdown {:.2} clock {:.2}", frame.seq, since_first, frame.time, frame.steps, r.countdown, r.clock);
                }
            }
            // The race's news for the player (race.js `showRace`): a missed checkpoint, the final lap.
            if let Some(me) = frame.race.as_ref().filter(|_| !self.watching).and_then(|r| r.trucks.first().map(|t| (t, r.laps, r.started))) {
                let (t, laps, started) = me;
                if t.missed && !self.news.0 {
                    race_message(&mut self.chat, &mut self.caption, &self.shell.settings, self.shell.strings().tr("Missed checkpoint! Turn around."), 3.0);
                }
                self.news.0 = t.missed;
                if !self.news.1 && laps > 1 && t.lap == laps && started && !t.finished && !t.out_of_race {
                    self.news.1 = true;
                    race_message(&mut self.chat, &mut self.caption, &self.shell.settings, self.shell.strings().tr("Final lap!"), 3.0);
                }
            }
            // The extension's HUD, messages and sounds, and Time Attack's laps (race.js `showExtension`, `timeAttackFrame`).
            if let (Some(m), Some(r)) = (self.mode.as_mut(), frame.race.as_ref()) {
                let strings = self.shell.strings();
                let t = |tag: &str, args: &[&str]| strings.t(tag, args);
                let pose = frame.trucks.first().map(|p| omc_rules::extensions::time_attack::GhostPose {
                    pos: p.current.pos,
                    euler: p.euler,
                    axles: p.current.axles,
                    steer: p.current.steer,
                    rear_steer: p.current.rear_steer,
                    tires: p.current.tire_angles,
                });
                let watched = if self.watching { self.rig.target } else { 0 };
                let (hud, news) = m.frame(r, pose, &self.names, watched, &t);
                self.mode_hud = hud;
                // A repaired truck's dents come out (`crash.repairOne`).
                for &i in &news.repaired {
                    run.sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::RepairOne(i)));
                }
                // Each one flashed (race.js `for (const message of view.flashes) flash(message, now)`).
                for text in news.flashes {
                    race_message(&mut self.chat, &mut self.caption, &self.shell.settings, text, 3.0);
                }
                for (kind, truck) in news.sounds {
                    let pos = frame.trucks.get(truck).map(|t| t.current.pos).unwrap_or_default();
                    match (kind, truck) {
                        ("yeehaw", 0) => self.audio.yeehaw(pos),
                        ("yeehaw", k) => self.audio.yeehaw_of(k, pos),
                        (_, 0) => self.audio.horn(pos),
                        (_, k) => self.audio.horn_of(k, pos),
                    }
                }
                // A beaten lap's ghost kept with the player's data (`saveUserData`; its key is refused there, as in
                // OpenMTM2: docs/OPENMTM2_BUGS.md).
                if let Some((key, text)) = news.save_ghost {
                    let _ = crate::user_data::UserData::new(&crate::storage::config_dir()).write(&key, &serde_json::Value::String(text));
                }
            }
            // Wheels damage's news (`looseWheelsFrame`), as the caption's.
            if let Some(w) = &frame.wheels {
                let strings = self.shell.strings();
                let lines = self.wheels_news.frame(w, &|tag: &str, args: &[&str]| strings.t(tag, args));
                // race.js 2230-2244: a wheel off 3 s, back on and the pit's count 2 s; the lines come as text alone, so 3 s.
                for text in lines {
                    race_message(&mut self.chat, &mut self.caption, &self.shell.settings, text, 3.0);
                }
            }
            // The end of the race (game/race-end.js): the RaceCam on the player at its finish, then the results.
            if let Some(r) = &frame.race {
                let trucks: Vec<EndTruck> = r.trucks.iter().map(|t| EndTruck { finished: t.finished, out_of_race: t.out_of_race, place: t.place }).collect();
                let end = self.race_end.update(r.clock, &trucks);
                if !self.watching {
                    self.rig.target = camera_after_end(self.rig.target, &end, self.end_target);
                }
                self.end_target = end.target;
                if end.just_finished {
                    self.rig.view = 4;
                }
                // A watched race stays on screen when it is over: the pause menu's Results goes on to them.
                if end.done && !self.finish_sent && self.watching && !self.watched_over {
                    self.watched_over = true;
                    race_message(&mut self.chat, &mut self.caption, &self.shell.settings, self.shell.strings().tr("The race is over. Esc: the pause menu, and Results"), 8.0);
                } else if end.done && !self.finish_sent && !self.watching {
                    self.finish_sent = true;
                    run.sim.send(SimCommand::Finish);
                }
            }
        }

        // The trucks drawn between the last two steps.
        // A tick that came late is carried on to the frame's time, one step at most (game/draw-time.js), so the trucks
        // never stand still for a frame and then jump two. Not while the simulation is held (paused, frozen, the
        // finish's run, a tick older than `DRAW_STALE_MS`): then the race stands at its newest tick.
        let alpha = match frame.at {
            Some(at) if !self.frozen => {
                let since_ms = if drawn >= at { (drawn - at).as_secs_f64() * 1e3 } else { -((at - drawn).as_secs_f64() * 1e3) };
                let raw = frame.alpha + since_ms / 1e3 / STEP;
                let held = self.paused || self.finish_sent || since_ms > omc_rules::draw_time::DRAW_STALE_MS;
                let alpha = if held { raw.clamp(0.0, 1.0) } else { omc_rules::draw_time::draw_alpha(frame.alpha, Some(0.0), Some(STEP), since_ms, omc_rules::draw_time::DRAW_AHEAD_STEPS) };
                if !held && raw > alpha + 1e-9 && raw > 1.0 && since_first >= settle {
                    self.held.0 += 1;
                    self.held.1 = self.held.1.max((raw - alpha) * STEP * 1e3);
                }
                alpha
            }
            _ => frame.alpha.clamp(0.0, 1.0),
        };
        // How far past its tick the frame drew the race (s): the keyframed models keep with it (race.js `drawAheadS`).
        let draw_ahead_s = (alpha - frame.alpha).max(0.0) * STEP;
        let w = self.world_ft;
        let mut shown: Vec<omc_render::TruckPose> = frame.trucks.iter().map(|t: &TruckFrame| interpolate_pose(&t.previous, &t.current, alpha, w)).collect();
        // A drawn truck is seated on the drawn ground, wheel by wheel; the simulation's truck stays where it is (race.js
        // `seated`).
        if let Some(g) = self.ground.as_deref() {
            let ice = g.ice_level_ft(self.weather);
            for (i, p) in shown.iter_mut().enumerate() {
                if let Some(seat) = self.slot_models.get(i).and_then(|&m| self.seats.get(m)) {
                    *p = crate::race_ground::seated(p, g, seat, ice);
                }
            }
        }
        let target = self.rig.target.min(shown.len().saturating_sub(1));
        let mut camera = CameraInput { position: [4096.0, 200.0, 4096.0], forward: [0.0, -0.3, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 60.0 };
        // The 3D cockpit the view sits in (race.js `seatCockpit3d`): its cockpit, the head's turn (radians) and its eye.
        let mut seated: Option<(usize, f64, omc_rules::cockpit3d::Eye)> = None;
        if !shown.is_empty() {
            // The world is a torus: the watched truck is drawn at the copy nearest where it was drawn last, every other
            // truck at the copy nearest it (race.js, MONSTER_EXE_ANALYSIS.md "The wrapping world").
            let anchor = self.draw_anchor.unwrap_or(shown[target].pos);
            shown[target].pos = nearest_copy(shown[target].pos, anchor, w);
            self.draw_anchor = Some(shown[target].pos);
            let watched_pos = shown[target].pos;
            for (i, p) in shown.iter_mut().enumerate() {
                if i != target {
                    p.pos = nearest_copy(p.pos, watched_pos, w);
                }
            }
            let tf = &frame.trucks[target];
            let watched = WatchedTruck { pos: watched_pos, matrix: shown[target].matrix, yaw: tf.yaw, course: tf.course, speed: tf.speed };
            let keys = camera_keys;
            let terrain = self.terrain.as_ref();
            let height = |x: f64, z: f64| terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
            // The views follow what is drawn (race.js `ground = scenery.surfaceAt`): the drawn ground with Smooth terrain.
            let ground = self.ground.as_deref();
            let down = self.ground_clock.down;
            let drawn_height = |x: f64, z: f64| ground.map_or_else(|| height(x, z), |g| g.surface_at(x, z, down));
            let centroid = course_centroid(&self.straights);
            // The blimp flies the course over what is drawn (race.js `createBlimp(straights, ground)`, `update(dt)`
            // while not paused), and in OMC over the drivable surface models too (the highest face under a point, CP4
            // .SRF meshes of a version 6 track; OpenMTM2 flies over the ground alone, docs/OPENMTM2_BUGS.md).
            let surfaces = self.surface_models.as_deref();
            let blimp_ground = |x: f64, z: f64| {
                let g = drawn_height(x, z);
                surfaces.and_then(|m| m.surface_below(x, omc_rules::blimp::SURFACE_PROBE_FT, z, 2.0 * omc_rules::blimp::SURFACE_PROBE_FT, None, |_, _| g)).unwrap_or(g)
            };
            if self.blimp_wanted && self.blimp.is_none() {
                self.blimp = Some(omc_rules::blimp::Blimp::new(&self.straights, &blimp_ground));
            }
            if let Some(b) = self.blimp.as_mut().filter(|_| !self.paused) {
                b.update(dt, &blimp_ground);
            }
            // CP4 beta 0.54 hotfix 4's chase cameras and the surface models (race.js `surfaces: surfaceSight`).
            let sight = self.surface_models.as_deref().map(|m| move |a: [f64; 3], b: [f64; 3]| m.segment_hit(&a, &b));
            let world = CameraWorld { height: &drawn_height, straights: &self.straights, centroid, surfaces: sight.as_ref().map(|f| f as omc_rules::cameras::BlockedFn) };
            let mut view = self.rig.frame_with_pad_turn(&watched, keys, pad_tilt, pad_camera.turn, if self.frozen { 0.0 } else { dt }, &world);
            // The free camera of a watched race flies instead (ui/fly-controller.js `step`, `apply`).
            if let Some(f) = self.flyer.as_mut().filter(|f| f.enabled()) {
                f.set_blocked(self.paused || self.finish_sent || self.shell.blocks_game_input());
                f.step(if self.paused { 0.0 } else { dt }, &height);
                view = f.view();
            }
            // Community Patch 4's 3D cockpit in place of the 2D one, where the truck the camera is on has one (race.js
            // `placeCameraNow`, render/cockpit3d.js `placeCamera`): its own eye and lens, the head turned by the View
            // keys and the self-centring right-stick look, shared with the fallback cockpit.
            let flying = self.flyer.as_ref().is_some_and(|f| f.enabled());
            let cockpit = (self.rig.view == 0 && dash_mode == 0 && !flying && self.shell.settings.cockpit3d)
                .then(|| self.slot_models.get(target).and_then(|m| self.looks.truck_cockpits.get(*m).copied().flatten()))
                .flatten()
                .filter(|k| *k < self.looks.cockpit_layouts.len());
            if let Some(k) = cockpit {
                    let layout = &self.looks.cockpit_layouts[k];
                    let (turn, (yaw, pitch)) = self.rig.cockpit_angles();
                    let eye = layout.eye.unwrap_or(omc_rules::cockpit3d::DEFAULT_EYE);
                    let e = omc_rules::cockpit3d::cockpit_camera(&shown[target].matrix, watched_pos, eye, turn, yaw, pitch);
                    view = omc_rules::camera_rig::CameraView { position: e.position, forward: e.forward, up: e.up, fov_deg: self.rig.cockpit_zoomed_fov(omc_rules::cockpit3d::layout_vertical_fov(layout)) };
                    seated = Some((k, turn, e));
            }
            // GOLD's Z-mode zoom (ui/gold-mode.js `setZoom`, three.js `camera.zoom`).
            let zoom = self.gold.zoom();
            if (zoom - 1.0).abs() > 1e-9 {
                view.fov_deg = 2.0 * ((view.fov_deg.to_radians() / 2.0).tan() / zoom).atan().to_degrees();
            }
            camera = CameraInput { position: view.position, forward: view.forward, up: view.up, fov_deg: view.fov_deg };            // The harness's own eye for a picture of the scenery (`OMC_SHOT_EYE=x,y,z,yaw,pitch`: game feet, degrees),
            // with --bench only.
            if let Some(e) = self.bench.as_ref().and(std::env::var("OMC_SHOT_EYE").ok()) {
                let v: Vec<f64> = e.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if let [x, y, z, yaw, pitch] = v[..] {
                    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
                    camera.position = [x, y, z];
                    camera.forward = [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()];
                    camera.up = [0.0, 1.0, 0.0];
                }
            }
            self.last_camera = (view.position, view.forward);
        }
        // A fly-by: no truck on the track, the free camera throughout.
        let fly_by = self.menu_flow.as_ref().is_some_and(|f| f.fly_by);
        if fly_by {
            shown.clear();
            if let Some(f) = self.flyer.as_mut() {
                let terrain = self.terrain.as_ref();
                let height = |x: f64, z: f64| terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0);
                f.set_blocked(self.paused || self.shell.blocks_game_input());
                f.step(if self.paused { 0.0 } else { dt }, &height);
                let v = f.view();
                camera = CameraInput { position: v.position, forward: v.forward, up: v.up, fov_deg: v.fov_deg };
                self.last_camera = (v.position, v.forward);
            }
        }
        // The sound of the frame, the camera the ear (race.js), and the result video once the results are in.
        self.audio.set_volumes(&self.shell.settings);
        let line = self.audio.frame(&crate::race_audio::RaceFrame { sim: frame, shown: &shown, camera: &camera, dt, view: self.rig.view, target, paused: self.paused, finishing: self.finish_sent, blimp: self.blimp.as_ref().map(|b| b.pos) });
        self.audio.results(frame.results.as_ref(), &self.shell.settings, self.args.hidden() || self.args.bench.is_some());
        // The announcer's text: a line of the chat box's log when a single-player race has it (race.js `sayPhrase`).
        if let Some(l) = line {
            match self.chat.as_mut().filter(|c| c.is_local()) {
                Some(c) => c.show(omc_rules::chat::ChatLine { name: omc_rules::chat::ANNOUNCER.into(), text: l.text, ..Default::default() }, &self.shell.settings),
                // Without it, the caption bar only when it shows nothing else (race.js `!caption.active`), for the line's
                // own time (commentary.js `textSeconds`).
                None if !self.race_hud.caption_active() => {
                    let secs = omc_rules::commentary::text_seconds(&l.text);
                    self.caption = Some((l.text, Instant::now(), secs));
                }
                None => {}
            }
        }
        let trucks: Vec<TruckDraw> = shown.iter().enumerate().map(|(i, p)| TruckDraw { model: self.slot_models.get(i).copied().unwrap_or(0), pose: *p }).collect();
        // OMC's wet and dirty trucks: each truck's grime on by what its tires stood on and the weather, then as drawn,
        // its body splashed above the tops of its tires.
        let grime: Vec<omc_render::renderer::TruckGrime> = match self.grime.as_mut() {
            Some(all) => {
                let still = self.paused || self.frozen;
                all.resize(trucks.len().max(all.len()), omc_rules::truck_grime::start(self.weather));
                (0..trucks.len())
                    .map(|i| {
                        if let Some(snd) = frame.sounds.get(i).filter(|_| !still) {
                            let input = omc_rules::truck_grime::GrimeIn {
                                weather: self.weather,
                                in_water: snd.in_water,
                                speed_ft_s: snd.speed,
                                tires: omc_rules::truck_grime::tire_kinds(&snd.tires.map(|t| (t.on_ground, t.surface))),
                            };
                            all[i] = omc_rules::truck_grime::step(&all[i], &input, dt);
                        }
                        let g = all[i];
                        let radius = self.slot_models.get(i).and_then(|&m| self.seats.get(m)).map_or(3.0, |s| s.radius);
                        omc_render::renderer::TruckGrime { wheels: g.wheels, body: g.body, tone: g.tone, wet: g.wet, line_ft: (radius + 0.3) as f32 }
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        // The shade under each truck with Natural light (scenery.js `contactShade`, render/contact-shade.js `update`): laid
        // on the ground as drawn with its snow, or in Snow on the ice over the water. The renderer draws it with Natural light.
        let contact: Vec<omc_render::ground::ContactPatch> = if self.enhanced {
            let down = self.ground_clock.down;
            let ice = self.terrain.as_ref().and_then(|t| t.water_level_ft).filter(|_| self.weather == 5);
            let laid = |x: f64, z: f64| {
                let h = match self.ground.as_deref() {
                    Some(g) => g.surface_at(x, z, down),
                    None => self.terrain.as_ref().map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
                };
                omc_rules::water::stand_on_ft(h, self.weather, ice)
            };
            shown
                .iter()
                .enumerate()
                .filter_map(|(i, p)| self.slot_models.get(i).and_then(|&m| self.seats.get(m)).and_then(|s| omc_render::ground::contact_patch(&s.hubs, s.radius, p, &laid)))
                .collect()
        } else {
            Vec::new()
        };
        // What the water's ripples read of each truck (race.js `scenery.stir`): its wheels' spin and its tire's radius.
        let water_spins: Vec<[f64; 4]> = (0..trucks.len()).map(|i| frame.sounds.get(i).map(|s| s.tires.map(|t| t.spin)).unwrap_or([f64::NAN; 4])).collect();
        let water_ground: Vec<[bool; 4]> = (0..trucks.len()).map(|i| frame.sounds.get(i).map(|s| s.tires.map(|t| t.on_ground)).unwrap_or([true; 4])).collect();
        // The drawn ground for the water's spray (race.js `ground`): Smooth terrain's surface, else the terrain.
        let (spray_terrain, spray_ground, spray_down) = (self.terrain.as_ref(), self.ground.as_deref(), self.ground_clock.down);
        let spray_height = move |x: f64, z: f64| match spray_ground {
            Some(g) => g.surface_at(x, z, spray_down),
            None => spray_terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
        };
        let water_in: Vec<bool> = (0..trucks.len()).map(|i| frame.sounds.get(i).is_some_and(|s| s.in_water)).collect();
        let water_radii: Vec<f64> = (0..trucks.len()).map(|i| self.slot_models.get(i).and_then(|&m| self.seats.get(m)).map(|s| s.radius).unwrap_or(0.0)).collect();
        // The lights the lamps throw on the ground (weather-scene.js `placeHeadlightPools`): with "Truck lamps" each truck's
        // own switch and own lamps, else the weather's lamps on every truck.
        let pool_trucks: Vec<omc_rules::truck_lights::PoolTruck> = shown
            .iter()
            .enumerate()
            .map(|(i, p)| crate::race_looks::pool_truck(p, self.lamps.get(i).copied().unwrap_or(0), self.slot_models.get(i).and_then(|&m| self.looks.truck_lamps.get(m)).map_or(&[], |l| l.as_slice())))
            .collect();
        let mut pools = crate::race_looks::ground_pools(&pool_trucks, self.shell.settings.truck_lamps, self.weather, camera.position);
        // Use exactly the same frame clock for the beacon's visible lamps and surface illumination.
        self.lamp_clock_ms += if self.paused { 0.0 } else { dt * 1000.0 };
        // The sparks' light in the dark (tire-effects.js `sparkLight`), with "Rich particles" in a race begun in it.
        pools.extend(self.effects.as_ref().and_then(|fx| fx.spark_light()));
        // Custom patch: reserve at most four rear lights, nearest the camera first.
        let mut rear_pools = Vec::new();
        let mut beacons = Vec::new();
        if self.shell.settings.truck_lamps {
            let daylight = omc_rules::weather::weather_look(self.weather).light;
            let mut rear = Vec::new();
            for (i, pose) in shown.iter().enumerate() {
                let Some(list) = self.slot_models.get(i).and_then(|&m| self.looks.truck_lamps.get(m)) else { continue };
                let tf = frame.trucks.get(i);
                let state = omc_rules::truck_lights::LampState {
                    lamps: self.lamps.get(i).copied().unwrap_or(0),
                    braking: tf.is_some_and(|t| t.brake_rear > omc_rules::truck_lights::BRAKE_ON),
                    reverse: tf.is_some_and(|t| t.gear == 2),
                    night: omc_rules::weather::weather_look(self.weather).headlights,
                    ..Default::default()
                };
                rear.extend(crate::race_looks::rear_pools(pose, list, &state, self.body_dents.knocks(i), daylight, self.lamp_clock_ms));
                if let Some(b) = self.slot_models.get(i).and_then(|&m| self.looks.truck_beacons.get(m)).filter(|b| !b.is_empty()) {
                    beacons.extend(crate::race_looks::beacon_pools(pose, list, b, &state, self.body_dents.knocks(i), daylight, self.lamp_clock_ms));
                }
            }
            let distance = |p: &omc_render::renderer::PoolLight| (p.position[0] as f64 - camera.position[0]).hypot(p.position[2] as f64 + camera.position[2]);
            rear.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            rear_pools.extend(rear.into_iter().take(4));
        }
        pools.extend(crate::race_looks::nearest_beacon_pools(beacons, camera.position));
        // The lamps, the cockpit the view sits in, the mirror and the drag tree (`race_looks`).
        let knocks: Vec<&[omc_rules::truck_lights::Knock]> = (0..shown.len()).map(|i| self.body_dents.knocks(i)).collect();
        let mirror_window = self.race_hud.race.art.cockpit.as_ref().and_then(|c| c.layout.as_ref()?.mirrors.first()).map(|m| m.location);
        let looks = crate::race_looks::frame_looks(
            &crate::race_looks::LooksCx {
                looks: &self.looks,
                settings: &self.shell.settings,
                frame,
                shown: &shown,
                target,
                slot_models: &self.slot_models,
                camera: &camera,
                seated,
                cockpit_look: self.rig.cockpit_angles().1,
                view: self.rig.view,
                dash_mode,
                turn: self.rig.cockpit_panel_turn(),
                flying: self.flyer.as_ref().is_some_and(|f| f.enabled()) || fly_by,
                fly_by,
                lamp_switches: &self.lamps,
                knocks: &knocks,
                weather: self.weather,
                lamp_clock_ms: self.lamp_clock_ms,
                mirror_window,
                size: run.renderer.size(),
            },
            &mut self.mirror_tick,
        );
        if let Some(face) = crate::race_looks::tree_face(&self.looks, frame, &mut self.tree_shown) {
            if let Some(layer) = self.looks.drag_tree {
                run.renderer.paint_layer(layer, omc_rules::drag_tree_face::TREE_FACE_SIZE as u32, omc_rules::drag_tree_face::TREE_FACE_SIZE as u32, &face);
            }
        }
        let race = frame.race.as_ref().filter(|_| !fly_by);
        let difficulty = self.menu_flow.as_ref().and_then(|f| f.request.as_ref()).map(|r| r.difficulty as i32).or(self.args.difficulty).unwrap_or(2);
        let board_strings = self.shell.strings();
        let race_skill = omc_rules::loading_bar::race_and_skill(&self.name, difficulty, &|tag, args| board_strings.t(tag, args));
        let cockpit_mode = dash_mode;
        // A name tag behind a hill or a building is not drawn (`name_sight`).
        let terrain = self.terrain.as_ref();
        let sight_height = |x: f64, z: f64| terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(f64::NEG_INFINITY);
        let hud_trucks: Vec<race_hud::HudTruck> = shown
            .iter()
            .enumerate()
            .map(|(i, p)| race_hud::HudTruck {
                hidden: crate::name_sight::truck_hidden(camera.position, p.pos, race_hud::BODY_UP_FT, race_hud::TAG_ABOVE_FT, &sight_height, self.world_ft, &self.sight_boxes),
                pos: p.pos,
                heading: frame.trucks.get(i).map(|t| t.yaw).unwrap_or(0.0),
                truck_name: self.race_hud.race.truck_names.get(i).cloned().unwrap_or_default(),
                driver: self.names.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        // The Drive Mode key's answer (race.js): the player's transfer case as it now is, in the caption for 2 s when it
        // changes (`flash`, not in a demo).
        if let Some(transfer) = frame.trucks.first().and_then(|t| t.transfer).filter(|&t| Some(t) != self.shown_transfer) {
            if self.shown_transfer.is_some() && !self.menu_flow.as_ref().is_some_and(|f| f.demo) {
                race_message(&mut self.chat, &mut self.caption, &self.shell.settings, race_hud::drive_mode_name(transfer).to_string(), 2.0);
            }
            self.shown_transfer = Some(transfer);
        }
        if let Some((text, at, seconds)) = self.caption.as_ref() {
            self.race_hud.say(text, *seconds, *at);
        }
        let watched = frame.trucks.get(target);
        let size = run.renderer.size();
        let strings = self.shell.strings();
        let tr = |s: &str| strings.tr(s);
        let mut hud = self.race_hud.build(&HudState {
            race,
            results: frame.results.as_ref(),
            settings: &self.shell.settings,
            size: [size.0 as f64, size.1 as f64],
            ppp: run.window.scale_factor(),
            dt: if self.paused { 0.0 } else { dt },
            camera,
            trucks: if fly_by { &[] } else { &hud_trucks },
            watched: target,
            player: (!self.watching).then_some(0),
            speed_ft: watched.map(|t| t.speed).unwrap_or(0.0),
            rpm: watched.map(|t| t.rpm).unwrap_or(0.0),
            gear: watched.map(|t| t.gear).unwrap_or(3),
            instruments_on: self.lamps.get(target).copied().unwrap_or(0) != 0,
            gears: watched.map(|t| t.gears).unwrap_or(3),
            // The indicator: the player's Evo vehicle's transfer case, shown all along (not with the camera flown free).
            drive: self.shown_transfer.filter(|_| self.player_evo && !(self.flyer.as_ref().is_some_and(|f| f.enabled()) || fly_by)),
            steer: shown.get(target).map(|p| p.steer).unwrap_or(0.0),
            view: self.rig.view,
            cockpit_mode,
            look: self.rig.cockpit_panel_turn(),
            flying: self.flyer.as_ref().is_some_and(|f| f.enabled()) || fly_by,
            // The panels' FPS counter shows the rate where they are up; the HUD's own in a race without them.
            fps: self.fps_shown.filter(|_| self.shell.ui.is_none()),
            paused: self.paused && self.replay.is_none(),
            names: &self.names,
            names_mode: self.names_mode.unwrap_or(self.shell.settings.names),
            mode: self.mode.as_ref().map(|_| &self.mode_hud),
            wheels: frame.wheels.as_ref(),
            tr: &tr,
            finishing: self.finish_sent.then(|| run.sim.finish_progress.load(std::sync::atomic::Ordering::Relaxed)),
            race_skill: (&race_skill.0, &race_skill.1),
            overlay: &self.overlay,
            cockpit3d: looks.cockpit3d,
            mirror: looks.hud_mirror,
        });
        if let (Some(preview), Some(player)) = (&frame.heli_preview, shown.first()) {
            use crate::sim_thread::HeliPreview;
            let size = [size.0 as f64, size.1 as f64];
            let near = |p| nearest_copy(p, player.pos, w);
            match preview {
                HeliPreview::Direct(drop) => race_hud::heli_path(&mut hud, size, &camera, &[player.pos, near(*drop)]),
                HeliPreview::Path(path) => {
                    let points: Vec<_> = path.vertices().map(near).collect();
                    race_hud::heli_path(&mut hud, size, &camera, &points);
                }
            }
        }
        let draw_ft = crate::race_settings::draw_distance_ft(&self.shell.settings);
        // After the camera is placed: the arrow faces it, and what the mode draws as the race runs (race.js).
        if let Some(rs) = self.race_scene.as_mut().filter(|_| !fly_by) {
            let (terrain, drawn) = (self.terrain.as_ref(), self.ground.as_deref());
            let floor = |x: f64, z: f64, _y: f64| match drawn {
                Some(g) => g.ground_at(x, z),
                None => terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
            };
            let lap_time = frame.race.as_ref().and_then(|r| r.trucks.first()).map(|t| t.lap_time).unwrap_or(0.0);
            let ghost = self.mode.as_ref().and_then(|m| m.ghost_pose(lap_time)).map(|g| (self.slot_models.first().copied().unwrap_or(0), g));
            let sf = crate::race_scene::SceneFrame {
                state: frame.race.as_ref().and_then(|r| r.extension.as_ref()),
                wheels: frame.wheels.as_ref(),
                shown: &shown,
                target,
                in_cab: self.rig.view == 0,
                camera: &camera,
                far: draw_ft as f64,
                time: self.launched.elapsed().as_secs_f64(),
                dt: if self.paused { 0.0 } else { dt },
                world_ft: self.world_ft,
                floor_at: &floor,
                ghost,
            };
            rs.frame(&mut run.renderer, &sf);
        }
        let sun_terrain = self.terrain.as_ref();
        let sun_ground = move |x: f64, z: f64| sun_terrain.map(|t| openphotex_sim::mtm2::ground_height_at(t, x, z, false)).unwrap_or(0.0);
        let sun_test: Option<&dyn Fn(f64, f64) -> f64> = sun_terrain.map(|_| &sun_ground as &dyn Fn(f64, f64) -> f64);
        let input = FrameInput {
            camera,
            trucks: &trucks,
            moved: &frame.moved,
            start_lights_on: race.is_some_and(|r| !r.started),
            fog: track_fog(self.weather, self.sky_average, draw_ft, self.ambience.as_ref()),
            draw_distance_ft: draw_ft,
            time_s: (began - first).as_secs_f64(),
            light: {
                // The weather's light with lightning's (weather-scene.js `applyLight`, `update`): the white sun and ambient
                // light by the weather's brightness and the flash, the sun by its share; the thunder after a bolt.
                let (flash, struck) = self.lightning.update(if self.paused { 0.0 } else { dt }, self.weather, &mut self.weather_random);
                if struck {
                    self.audio.thunder();
                }
                let (ambient, sun, _) = omc_rules::lightning::weather_light(self.weather, flash);
                Light { ambient: ambient as f32, sun: sun as f32, weather: self.weather, flash: flash as f32 }
            },
            backdrops: self.args.backdrops,
            hud: &hud,
            layer: None,
            race: omc_render::renderer::RaceDraw {
                inside: looks.inside,
                lamps: &looks.lamps,
                lamp_glows: &looks.glows,
                grime: &grime,
                cockpit: looks.cockpit,
                mirror: looks.mirror,
                drag_beams: self.shell.settings.drag_beams,
                centre_shift: looks.centre_shift,
                // The water (omc-render water.rs): CP4's tide, and whether the race stands still.
                water: omc_render::water::WaterInput { ground: Some(&spray_height), tide_ft: race.and_then(|r| r.tide_ft), paused: self.paused, spins: &water_spins, radii: &water_radii, on_ground: &water_ground, in_water: &water_in },
                // The sun, the moon and the lens flare in the enhanced look (race.js), the flare's rays marched over the
                // ground (`sunBlocked` over `groundHeightAt`).
                sun: self.enhanced.then_some(omc_render::renderer::SunDraw { test: sun_test.map(|h| omc_render::sun_flare::SunTest { height_at: h, wraps: true, world_ft: self.world_ft }), flare: self.shell.settings.sun_flare }),
                contact: &contact,
                pools: &pools,
                rear_pools: &rear_pools,
                // The classic ground's lit twin in the weathers that light the lamps (weather-scene.js `set`).
                ground_lit: omc_rules::weather::weather_look(self.weather).headlights,
                // What the extension mode does to the trucks, its loose wheels and Time Attack's ghost (race_scene).
                ghost: self.race_scene.as_ref().and_then(|s| s.ghost).filter(|_| !fly_by),
                truck_looks: self.race_scene.as_ref().filter(|_| !fly_by).map_or(&[][..], |s| &s.looks),
                loose_tires: self.race_scene.as_ref().filter(|_| !fly_by).map_or(&[][..], |s| &s.loose),
            },
        };
        // The harness's picture: the last frame of the measurement is drawn where it can be read back.
        run.renderer.draw_offscreen = self.args.hidden() || (self.args.shot.is_some() && self.args.bench.is_some_and(|secs| since_first >= settle + secs));
        // The panels' egui pass, drawn over the HUD; their actions are the screen flow's.
        let (pause_menu, prompt, strings) = (&mut self.pause_menu, &mut self.prompt, self.shell.strings());
        let show_pause = self.paused && self.replay.is_none() && !self.shell.console.is_open();
        let mut picked = None;
        let mut load_sit = None;
        // race.js `loop`: the FPS counter follows the Options at once and takes every drawn frame's time.
        if let Some(ui) = self.shell.ui.as_mut() {
            if ui.fps.visible() != self.shell.settings.fps_counter {
                ui.fps.set_visible(self.shell.settings.fps_counter);
            }
            // The process clock, as performance.now(): it never goes back between races.
            ui.fps.update(self.counted_dt, (began - self.launched).as_secs_f64() * 1000.0);
            ui.race_frame = true;
        }
        let (chat, net) = (&mut self.chat, self.net.as_ref().map(|n| n.net.clone()));
        let mut chat_settings = self.shell.settings.clone();
        let chat_strings = self.shell.strings();
        let chat_t = |tag: &str, args: &[String]| chat_strings.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>());
        let actions = self.shell.frame_with(&run.window, &mut run.renderer, &mut self.pads, &hud, |ctx| {
            if let Some(c) = chat.as_mut() {
                c.ui(ctx, net.as_ref().map(|n| n.borrow()).as_deref(), &mut chat_settings, &chat_t);
            }
            if show_pause {
                picked = pause_menu.show(ctx, &strings, &buttons);
            }
            if let Some(text) = prompt.as_mut() {
                load_sit = crate::gold::show_prompt(ctx, &strings, text);
            }
        });
        // Driving, no egui widget keeps the focus: egui-winit would hand it every key (race.js's keys go to the window
        // unless a dialog, the console or GOLD's prompt is up).
        if chat_settings.net.muted != self.shell.settings.net.muted {
            self.shell.settings.net.muted = chat_settings.net.muted;
            if let Err(e) = self.shell.storage.save_settings(&self.shell.settings) {
                eprintln!("{}: {e}", crate::product::NAME);
            }
        }
        if self.prompt.is_none() && !self.shell.blocks_game_input() && !self.chat.as_ref().is_some_and(|c| c.typing) {
            run.renderer.egui_context().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        // GOLD's screenshot: this frame drawn where it can be read back.
        let shoot = self.shot.is_some();
        if shoot {
            run.renderer.draw_offscreen = true;
        }
        // Options' V-sync, at once (render/xr/xr-host.js reads it every frame); `--vsync` overrides it.
        run.renderer.set_vsync(wanted_vsync(self.args.vsync, self.args.bench.is_some(), self.shell.settings.vsync));
        // What the trucks throw up and leave behind ("Rich particles": race.js `tireFx.update`, `hit`, `touch`).
        if let Some(fx) = self.effects.as_mut().filter(|_| !fly_by) {
            // The snow and the puddles a wheel stands in (scenery.js `snowLying`, `puddleAt`).
            let c = &self.ground_clock;
            fx.ground = crate::race_effects::GroundState { snow_down: c.down, wet: c.wet, filled: c.filled };
            let size = run.renderer.size();
            let rf = crate::race_effects::RaceFrame {
                sim: frame,
                shown: &shown,
                models: &self.truck_models,
                slot_models: &self.slot_models,
                seats: &self.seats,
                camera: &camera,
                aspect: size.0 as f64 / size.1.max(1) as f64,
                world_ft: self.world_ft,
                bodies: Some(&self.body_dents),
            };
            let still = self.paused || self.frozen;
            fx.race_frame(&rf, if still { 0.0 } else { dt }, crate::tire_debris::race_flags(&self.shell.settings), self.terrain.as_ref(), &mut self.hits_seen);
            // The extension mode's sparks (combat-scene.js `effects.touch`): every hit and a bare axle end dragging.
            for s in self.race_scene.as_ref().map_or(&[][..], |s| &s.sparks) {
                fx.touch(s.truck, s.pos, s.steps, s.force, s.speed, crate::tire_debris::race_flags(&self.shell.settings), true, self.terrain.as_ref(), &|_, _| None);
            }
            run.renderer.upload_particles(&fx.pool);
            run.renderer.update_ruts(&mut fx.ring, self.weather == 5);
            run.renderer.mark_ice(&fx.ice_strikes, &fx.ice_drags);
        }
        if let Some(fx) = self.classic.as_mut().filter(|_| !fly_by) {
            let rf = crate::race_effects::RaceFrame {
                sim: frame,
                shown: &shown,
                models: &self.truck_models,
                slot_models: &self.slot_models,
                seats: &self.seats,
                camera: &camera,
                aspect: 1.0,
                world_ft: self.world_ft,
                bodies: None,
            };
            let still = self.paused || self.frozen;
            // With Natural light dust is as dim as the ground it rose from (race.js `light`).
            let light = if self.shell.settings.natural_light { (omc_rules::weather::weather_look(self.weather).light * 1.15).min(1.0) } else { 1.0 };
            fx.race_frame(&rf, if still { 0.0 } else { dt }, crate::tire_debris::race_flags(&self.shell.settings), self.terrain.as_ref(), light, &mut self.hits_seen);
            for s in self.race_scene.as_ref().map_or(&[][..], |s| &s.sparks) {
                fx.touch(s.truck, s.pos, s.steps, s.force, s.speed, crate::tire_debris::race_flags(&self.shell.settings), true);
            }
            run.renderer.upload_classic(&mut fx.out, &camera);
        }
        // 4x4 Evolution's and MTM1's tire debris (race.js `evoParticles.update`, `mtm1Particles.update`).
        if let Some(d) = self.debris.as_mut().filter(|_| !fly_by) {
            let size = run.renderer.size();
            let rf = crate::race_effects::RaceFrame {
                sim: frame,
                shown: &shown,
                models: &self.truck_models,
                slot_models: &self.slot_models,
                seats: &self.seats,
                camera: &camera,
                aspect: size.0 as f64 / size.1.max(1) as f64,
                world_ft: self.world_ft,
                bodies: None,
            };
            let (terrain, drawn) = (self.terrain.as_ref(), self.ground.as_deref());
            let ground = |x: f64, z: f64| match drawn {
                Some(g) => g.ground_at(x, z),
                None => terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
            };
            let still = self.paused || self.frozen;
            d.frame(&rf, if still { 0.0 } else { dt }, &ground, size.1);
            run.renderer.upload_tire_debris(&mut d.out);
        }
        // 4x4 Evolution's grass around the camera, lying down under the trucks, and AI life's birds over the drawn ground
        // (race.js `grassPressers`, `evoLife.update`).
        if let Some(evo) = self.evo.as_mut() {
            let (terrain, ground) = (self.terrain.as_ref(), self.ground.as_deref());
            let stand = |x: f64, z: f64| match ground {
                Some(g) => g.ground_at(x, z),
                None => terrain.map(|t| terrain_height_at(t, x, z)).unwrap_or(0.0),
            };
            let at: Vec<[f64; 3]> = shown.iter().map(|p| p.pos).collect();
            let presses: Vec<f64> = (0..shown.len()).map(|i| self.slot_models.get(i).and_then(|&m| self.seats.get(m)).map_or(0.0, crate::evo_scenery::presses)).collect();
            evo.frame(&mut run.renderer, &input.camera, if self.paused { 0.0 } else { dt }, terrain, &stand, &at, &presses);
        }
        // The recovery helicopters (race.js `helicopters.update`), each at the copy nearest the watched truck.
        let watched = shown.get(target).map(|p| p.pos);
        let flights: Vec<Option<omc_render::heli::HeliDraw>> = frame
            .trucks
            .iter()
            .map(|t| heli_draw(t.previous_heli, t.heli, alpha, w, watched))
            .collect();
        run.renderer.update_helis(&flights, if self.paused { 0.0 } else { dt });
        // The blimp at the copy nearest the camera, not drawn from its own BlimpCam (race.js `blimpObject`).
        run.renderer.update_blimp(self.blimp.as_ref().filter(|_| self.rig.view != 3).map(|b| (nearest_copy(b.pos, input.camera.position, w), b.heading)));
        // The keyframed placed models (track-scene.js `updateTrackWorld`): the world's clock runs on in a race, paused
        // or not (race.js passes the frame's step), and stops with a paused fly-by (fly-by.js). In a race they stand on
        // the session's race clock when it has one (race.js `keyframeClock`) and the top-crush cabs at their crush.
        let world_dt = if fly_by && self.paused { 0.0 } else { dt };
        let crush = (!frame.crush.is_empty()).then_some(frame.crush.as_slice());
        run.renderer.advance_keyframes(world_dt, if fly_by { None } else { frame.keyframe_clock.map(|c| c + draw_ahead_s) }, crush);
        // A replay is drawn whole (OpenMTM2's replay screen culls nothing).
        run.renderer.set_occlusion_active(self.replay.is_none());
        // The harness's collision boxes (`OMC_SHOT_BOXES=1` wireframe, `2` solid, with --bench only): GOLD's Ctrl+B.
        if let (false, Some(n)) = (self.boxes_shot, self.bench.as_ref().and(std::env::var("OMC_SHOT_BOXES").ok()).and_then(|n| n.parse::<u32>().ok())) {
            self.boxes_shot = true;
            for _ in 0..n {
                run.renderer.cycle_collision_overlay(&self.collision_boxes);
            }
        }
        let render_began = Instant::now();
        let stats = run.renderer.render(&input);
        let render_ms = render_began.elapsed().as_secs_f64() * 1e3;
        if let Some(file) = self.shot.take() {
            run.renderer.wait_idle();
            let said = match run.renderer.read_hidden_frame() {
                Some((w, h, px)) => {
                    let dir = crate::storage::config_dir().join("screenshots");
                    let path = dir.join(&file);
                    match std::fs::create_dir_all(&dir).map_err(|e| e.to_string()).and_then(|_| crate::bench::write_bmp(&path.to_string_lossy(), w, h, &px).map_err(|e| e.to_string())) {
                        Ok(()) => format!("Saved {file}"),
                        Err(e) => e,
                    }
                }
                None => "No picture was drawn.".into(),
            };
            self.flash(said);
        }
        self.after_panels(actions, picked, load_sit);
        let end = Instant::now();
        if let Some(r) = self.run.as_ref() {
            crate::hitch_log::frame(&crate::hitch_log::FrameTimes {
                at_s: since_first,
                gap_ms,
                work_ms: (end - began).as_secs_f64() * 1e3,
                sim_wait_ms,
                render_ms,
                record_ms: stats.cpu_ms,
                gpu_ms: stats.gpu.as_ref().map(|g| g.span),
                steps: r.frame.steps,
                tick_ms: r.frame.tick_ms,
                draw_calls: stats.draw_calls,
                idle: self.paused || self.frozen || stats.skipped || stats.offscreen,
            });
        }
        if !stats.skipped {
            if stats.offscreen && since_first >= settle {
                self.offscreen_frames += 1;
            }
            if self.args.load_ms.is_none() {
                let load = (end - self.launched).as_secs_f64() * 1e3;
                let stages: Vec<String> = self.load_times.stages.iter().map(|(s, ms)| format!("{s} {ms:.0}")).collect();
                eprintln!("load: {load:.0} ms from launch to the first frame ({} ms)", stages.join(", "));
                self.args.load_ms = Some(load);
                // The race's pipelines are built: the shader cache kept now, not only at the end of the run.
                crate::storage::save_pipeline_cache();
            }
            if let (Some(b), Some(last)) = (self.bench.as_mut(), self.last_frame_end) {
                if since_first >= settle {
                    b.frame((end - last).as_secs_f64() * 1e3, (end - began).as_secs_f64() * 1e3, &stats);
                }
            }
        }
        // The FPS counter, over half a second.
        self.fps.0 += self.counted_dt;
        if !stats.skipped && self.counted_dt > 0.0 {
            self.fps.1 += 1;
        }
        if self.fps.2.elapsed().as_secs_f64() >= 0.5 {
            self.fps_shown = Some(self.fps.1 as f64 / self.fps.0.max(1e-6));
            self.fps = (0.0, 0, Instant::now());
        }
        self.last_frame_end = Some(end);

        if self.quit_requested {
            event_loop.exit();
        }
        if let Some(secs) = self.args.bench {
            if since_first >= settle + secs {
                self.finish_bench();
                event_loop.exit();
            }
        }
    }

    fn finish_bench(&mut self) {
        let (Some(b), Some(run)) = (self.bench.take(), self.run.as_ref()) else { return };
        run.renderer.wait_idle();
        if let Some(path) = &self.args.shot {
            match run.renderer.read_hidden_frame() {
                Some((w, h, px)) => {
                    if let Err(e) = crate::bench::write_bmp(path, w, h, &px) {
                        eprintln!("{path}: {e}");
                    }
                }
                None => eprintln!("--shot: no picture was drawn"),
            }
        }
        let (w, h) = run.renderer.size();
        let meta = serde_json::json!({
            "product": crate::product::watermark(),
            "fixture": self.name,
            "mode": if self.frozen { "freeze" } else if self.args.autopilot { "autopilot" } else { "drive" },
            "seconds": self.args.bench,
            "settleSeconds": self.args.settle,
            "size": [w, h],
            "scale": run.window.scale_factor(),
            "adapter": run.renderer.adapter(),
            "backend": run.renderer.backend(),
            "presentMode": run.renderer.present_mode(),
            "gpuTiming": run.renderer.has_gpu_timing(),
            // The Enhanced graphics preset, the anti-aliasing and the picture size the race was drawn with.
            "graphics": self.shell.settings.graphics.as_str(),
            "aa": omc_rules::aa::aa_for(&self.shell.settings).as_str(),
            "renderScale": self.shell.settings.render_scale,
            // Frames drawn while the window could not be shown (the screen locked): measured, not presented.
            "framesNotPresented": self.offscreen_frames,
            // Frames drawn with the trucks held because the simulation's tick came late, and the longest hold.
            "simHeld": { "frames": self.held.0, "maxMs": (self.held.1 * 100.0).round() / 100.0 },
            "trucks": self.truck_count,
            "view": self.rig.view_name(),
            "sceneTriangles": self.triangles_loaded,
            "loadMs": self.args.load_ms.map(|v| v.round()),
            "loadStagesMs": self.load_times.stages.iter().map(|(s, ms)| serde_json::json!([s, (ms * 10.0).round() / 10.0])).collect::<Vec<_>>(),
            "memory": { "peakRssBytes": peak_rss(), "gpuBytes": run.renderer.gpu_bytes() },
            // An extension race (`--game-mode`): the mode's last public state (its runtime's `view`).
            "extension": run.frame.race.as_ref().and_then(|r| r.extension.clone()),
            // Wheels damage's view, with the mutator on (a dev check's report).
            "wheels": run.frame.wheels.clone(),
        });
        let report = serde_json::to_string_pretty(&b.report(meta)).unwrap_or_default();
        match &self.args.out {
            Some(path) => {
                if let Err(e) = std::fs::write(path, &report) {
                    eprintln!("{path}: {e}");
                    self.exit_code = 1;
                }
            }
            None => println!("{report}"),
        }
    }
}

/// The longest a frame waits for the session's tick that takes a step boundary just passed, ms.
const SIM_WAIT_MS: u64 = 4;

/// How long the camera's keys and the wheel rest before each view's tilt and zoom are written (race.js `zoomSave`).
const KEEP_CAMERA_S: f64 = 0.4;

/// Use the truck's draw time, including its one step of extrapolation, so the airframe
/// stays above the load between ticks. Visibility follows the current tick.
fn heli_draw(previous: Option<HeliVisual>, current: Option<HeliVisual>, alpha: f64, world_ft: f64, watched: Option<[f64; 3]>) -> Option<omc_render::heli::HeliDraw> {
    use std::f64::consts::{PI, TAU};

    let mut h = current?;
    if let Some(prev) = previous {
        let t = alpha.clamp(0.0, 2.0);
        let from = nearest_copy(prev.pos, h.pos, world_ft);
        h.pos = std::array::from_fn(|i| from[i] + (h.pos[i] - from[i]) * t);
        let turn = (h.heading - prev.heading + PI).rem_euclid(TAU) - PI;
        h.heading = prev.heading + turn * t;
    }
    let pos = watched.map_or(h.pos, |at| nearest_copy(h.pos, at, world_ft));
    Some(omc_render::heli::HeliDraw { pos, heading: h.heading, teryl: h.teryl })
}

#[cfg(test)]
mod heli_tests {
    use super::{heli_draw, HeliVisual};

    #[test]
    fn follows_truck_across_seam_and_on_late_ticks() {
        let a = HeliVisual { pos: [99.0, 12.0, 4.0], heading: 179_f64.to_radians(), teryl: false };
        let b = HeliVisual { pos: [1.0, 14.0, 6.0], heading: -179_f64.to_radians(), teryl: false };
        let draw = |alpha| heli_draw(Some(a), Some(b), alpha, 100.0, Some(a.pos)).unwrap();
        assert_eq!(draw(0.5).pos, [100.0, 13.0, 5.0]);
        assert!((draw(0.5).heading.to_degrees() - 180.0).abs() < 1e-9);
        assert_eq!(draw(1.5).pos, [102.0, 15.0, 7.0]);
        assert_eq!(draw(3.0).pos, [103.0, 16.0, 8.0]);
    }

    #[test]
    fn visibility_follows_current_tick() {
        let h = HeliVisual { pos: [5.0, 9.0, 1.0], heading: 0.7, teryl: true };
        let first = heli_draw(None, Some(h), 0.5, 100.0, None).unwrap();
        assert_eq!(first.pos, h.pos);
        assert_eq!(first.heading, h.heading);
        assert!(first.teryl);
        assert!(heli_draw(Some(h), None, 0.5, 100.0, None).is_none());
    }
}

/// A race message (race.js `say`): a notice in a single-player race's chat box when it has one (`soloChat.notice`),
/// else the caption bar's (`caption.show`). The fields apart, for the frame's code that holds the running race.
fn race_message(chat: &mut Option<crate::race_chat::RaceChat>, caption: &mut Option<(String, Instant, f64)>, settings: &omc_rules::settings::Settings, text: String, seconds: f64) {
    match chat.as_mut().filter(|c| c.is_local()) {
        Some(c) => c.tell(text, settings),
        None => *caption = Some((text, Instant::now(), seconds)),
    }
}

/// How a race the menus started is left.
#[derive(Debug, Clone, Default)]
pub(crate) struct MenuFlow {
    pub demo: bool,
    /// A key was pressed during the demo, or a replay from the menus closed: back to the menus.
    pub left: bool,
    /// The race's request (race.js `params`), for Restart race and the console's restarts.
    pub request: Option<omc_ui::bitmap::context::RaceRequest>,
    /// The race left another way than its end (`RaceExit`).
    pub exit: Option<RaceExit>,
    /// A replay from the menus (the Winner's Circle's Instant Replay, Options' Instant Replay): its close goes back.
    pub replay_only: bool,
    /// A fly-by (`fly_by`): no trucks, no race, the free camera throughout.
    pub fly_by: bool,
}

/// The window and the renderer (`start`'s first half; the menus open them once for every screen and race).
/// The switches the first race is drawn with, from its window and the graphics chip's name (`RenderOptions::first`).
pub(crate) type FirstVisuals<'a> = &'a dyn Fn(&Window, &str) -> omc_render::RenderVisuals;

/// The window's first size in points (`open_window` without `--size`): 16:9, three quarters of the screen (`screen`,
/// points) at most, never under 960 x 540 unless the screen is smaller; 1280 x 720 with no screen known.
fn start_size(screen: Option<(f64, f64)>) -> (f64, f64) {
    let Some((sw, sh)) = screen.filter(|(w, h)| *w > 0.0 && *h > 0.0) else { return (1280.0, 720.0) };
    let w = (sw * 0.75).min(sh * 0.75 * 16.0 / 9.0).max(960.0).min(sw).min(sh * 16.0 / 9.0);
    (w.round(), (w * 9.0 / 16.0).round())
}

/// `shader_cache`: Options' Saved shader cache (`RenderOptions::pipeline_cache`); `ray_query`: Options' Ray-traced
/// shadows (`RenderOptions::ray_query`).
pub(crate) fn open_window(args: &Args, event_loop: &ActiveEventLoop, filtered: bool, shader_cache: bool, ray_query: bool, first: Option<FirstVisuals>) -> Result<(Arc<Window>, Renderer), String> {
    let mut attrs = Window::default_attributes().with_title(crate::product::watermark());
    match args.size {
        // `--size`: exactly that many pixels, fixed (the test runs and the benchmarks).
        Some(size) => attrs = attrs.with_inner_size(PhysicalSize::new(size.0, size.1)).with_resizable(false),
        // Otherwise sized to the screen in points, so a Retina or high-DPI screen gets the same share of itself.
        None => {
            let screen = event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next()).map(|m| {
                let s = m.size().to_logical::<f64>(m.scale_factor());
                (s.width, s.height)
            });
            let (w, h) = start_size(screen);
            attrs = attrs.with_inner_size(winit::dpi::LogicalSize::new(w, h));
        }
    }
    // Hidden (`--hidden`, the test runs): never shown nor activated, every frame drawn offscreen.
    let hidden = args.hidden();
    if args.fullscreen && !hidden {
        attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
    }
    // Linux: the Wayland app id and X11 class "openmetalcrush", the desktop entry's name (tools/release/package-linux.sh),
    // so the desktop shows its icon for the window.
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
        attrs = WindowAttributesExtWayland::with_name(attrs, "openmetalcrush", "openmetalcrush");
        attrs = WindowAttributesExtX11::with_name(attrs, "openmetalcrush", "openmetalcrush");
    }
    let window = Arc::new(event_loop.create_window(attrs.with_visible(!hidden).with_active(!hidden)).map_err(|e| e.to_string())?);
    // A window behind the others is occluded and draws nothing (macOS): it comes to the front.
    if !hidden {
        window.focus_window();
    }
    let inner = window.inner_size();
    // The first frames' V-sync until the Options are read (`wanted_vsync`, every frame).
    let vsync = args.vsync.unwrap_or(args.bench.is_none());
    let renderer = Renderer::new(window.clone(), (inner.width, inner.height), window.scale_factor(), RenderOptions { vsync, filtered, draw_when_hidden: args.bench.is_some() || hidden, first: first.map(|f| f(&window, &omc_render::gpu_name().unwrap_or_default())), pipeline_cache: shader_cache.then_some(crate::storage::load_pipeline_cache as omc_render::pipeline_cache::CacheLoad), ray_query: ray_query || args.rt_shadows })
        .map_err(|e| e.to_string())?;
    eprintln!("{}: graphics {}", crate::product::NAME, renderer.adapter());
    if renderer.software() {
        eprintln!("{}: {}", crate::product::NAME, software_warning(renderer.adapter_name()).replace("\n\n", " "));
    }
    Ok((window, renderer))
}

/// The start's message when the renderer draws on the processor (`Renderer::software`), also written to the log.
pub(crate) fn software_warning(adapter: &str) -> String {
    format!(
        "No Direct3D 12 or Vulkan graphics driver was found, so {} is drawing on the processor ({adapter}). Expect a low frame rate, a hot computer and choppy sound.\n\nInstall the latest driver for your graphics card. In a virtual machine, its virtual graphics card may not offer Direct3D 12 or Vulkan.",
        crate::product::NAME
    )
}

/// A small xorshift for the rumble's shake sizes (the JS's Math.random).
/// The cockpit view's G state (race.js `cockpitMode`, kept in the settings): 0 the cockpit, 1 no cockpit with the
/// gauges, 2 neither.
fn cockpit_mode(settings: &omc_rules::settings::Settings) -> u32 {
    settings.extra.get("cockpitMode").and_then(|v| v.as_u64()).map(|v| v.min(2) as u32).unwrap_or(0)
}

fn xorshift(mut s: u64) -> impl FnMut() -> f64 + Send {
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.run.is_some() {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        if let Err(e) = self.start(event_loop) {
            eprintln!("{}: {e}", crate::product::NAME);
            self.exit_code = 1;
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // The panels and the console first: what they take, the game does not see.
        let taken = self.run.as_ref().is_some_and(|r| self.shell.on_window_event(&r.window, &event, self.modifiers));
        if taken && matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. }) {
            self.keyboard.blur();
            // A button let go over a panel is no longer held on the picture.
            if let WindowEvent::MouseInput { state: ElementState::Released, .. } = event {
                self.mouse_held = 0;
            }
            // Over the replay's bar the mouse is the bar's: its look starts afresh off it.
            if let (Some(v), WindowEvent::CursorMoved { .. }) = (self.replay.as_mut(), &event) {
                v.mouse_left();
            }
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                // The views' tilts and zooms not yet written, kept for the next game.
                if self.keep_camera(true) {
                    self.save_settings();
                }
                event_loop.exit()
            }
            WindowEvent::Resized(size) => {
                if let Some(r) = self.run.as_mut() {
                    r.renderer.resize(size.width, size.height, r.window.scale_factor());
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(r) = self.run.as_mut() {
                    let s = r.window.inner_size();
                    r.renderer.resize(s.width, s.height, scale_factor);
                }
            }
            WindowEvent::Focused(false) => {
                self.keyboard.blur();
                self.mouse_held = 0;
                if let Some(v) = self.replay.as_mut() {
                    v.blur();
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.on_key(code, event.state == ElementState::Pressed, event.repeat, event_loop);
                }
            }
            // The instant replay's mouse (replay.js `onLookMove`, `onWheel`, and its free camera's).
            WindowEvent::CursorMoved { position, .. } if self.replay.is_some() => {
                let (held, free_look) = (self.mouse_held != 0, self.shell.settings.replay_free_look);
                let mouse_enabled = self.shell.settings.free_look;
                if let Some(v) = self.replay.as_mut() {
                    if mouse_enabled {
                        v.mouse_move(position.x, position.y, held, free_look);
                    } else {
                        v.mouse_left();
                    }
                }
                self.last_cursor = Some((position.x, position.y));
            }
            WindowEvent::MouseInput { state, button, .. } if self.replay.is_some() => {
                let b = match button {
                    winit::event::MouseButton::Left => 0,
                    winit::event::MouseButton::Middle => 1,
                    winit::event::MouseButton::Right => 2,
                    _ => 3,
                };
                let pressed = state == ElementState::Pressed;
                if pressed {
                    self.mouse_held |= 1 << b;
                } else {
                    self.mouse_held &= !(1 << b);
                }
                if let Some(v) = self.replay.as_mut() {
                    if !pressed || self.shell.settings.free_look { v.mouse_button(b, pressed); }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.replay.is_some() => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y as f64 * 100.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y,
                };
                if let (Some(v), Some(dy)) = (self.replay.as_mut(), self.shell.settings.camera_wheel_delta(dy)) {
                    v.wheel(dy);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                match self.flyer.as_mut().filter(|f| f.enabled()) {
                    Some(f) => {
                        if self.shell.settings.free_look { f.mouse_move(position.x, position.y); }
                    },
                    None => {
                        // Not while paused nor under a panel (race.js `lookFree`): the mouse is the menu's then.
                        if let (Some((x, y)), true) = (self.last_cursor, self.look_free() && self.shell.settings.free_look) {
                            self.rig.mouse_move(position.x - x, position.y - y, self.mouse_held != 0);
                        }
                    }
                }
                self.last_cursor = Some((position.x, position.y));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let b = match button {
                    winit::event::MouseButton::Left => 0,
                    winit::event::MouseButton::Middle => 1,
                    winit::event::MouseButton::Right => 2,
                    _ => 3,
                };
                if state == ElementState::Pressed {
                    self.mouse_held |= 1 << b;
                } else {
                    self.mouse_held &= !(1 << b);
                }
                if let Some(f) = self.flyer.as_mut().filter(|f| f.enabled()) {
                    let (x, y) = self.last_cursor.unwrap_or_default();
                    if state == ElementState::Pressed && self.shell.settings.free_look {
                        f.mouse_down(b, x, y);
                    } else {
                        f.mouse_up();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.last_cursor = None;
                if let Some(v) = self.replay.as_mut() {
                    v.mouse_left();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y as f64 * 100.0,
                    MouseScrollDelta::PixelDelta(p) => -p.y,
                };
                if let Some(dy) = self.shell.settings.camera_wheel_delta(dy).filter(|_| self.look_free()) {
                    if !self.flyer.as_mut().filter(|f| f.enabled()).is_some_and(|f| f.wheel(dy)) {
                        self.rig.wheel(dy);
                    }
                }
            }
            // Drawn once due under Options' frame rate limit (`FramePacer`).
            WindowEvent::RedrawRequested if self.run.is_some() => {
                let interval = self.pacing_interval_ms();
                if self.pacer.take(interval, self.launched) {
                    self.frame(event_loop);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(r) = &self.run {
            let interval = self.pacing_interval_ms();
            self.pacer.ask(interval, self.launched, event_loop, &r.window, r.renderer.surface_hidden());
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.audio.end();
        if let Some(r) = self.run.as_mut() {
            r.sim.stop();
            r.renderer.wait_idle();
        }
        crate::storage::save_pipeline_cache();
    }
}

/// A network race (race.js `params.net`; `race_net`, `race_chat`, `net_console`).
impl App {
    /// The network race's start, once every machine has loaded (race.js after `await net.link.sync()`): the glue for
    /// its entrants, the race's end waiting for every other human, no GOLD, and the console's commands as a network
    /// race keeps them.
    pub(crate) fn attach_net(&mut self, net: std::rc::Rc<std::cell::RefCell<crate::net::Net>>, params: omc_ui::bitmap::context::NetRaceParams, entrants: Vec<omc_ui::bitmap::context::NetEntrant>) {
        let Some(run) = self.run.as_ref() else { return };
        let mode = self.request().and_then(|r| omc_rules::extensions::extension_by_id(&r.game_mode)).map(|e| e.id);
        let rn = crate::race_net::RaceNet::new(net.clone(), params, entrants, &run.sim, mode);
        let summit = self.request().is_some_and(|r| r.mode == "summit") || self.own_race_mode();
        self.race_end = RaceEnd::new(summit, false, rn.remote_humans());
        self.gold = crate::gold::Gold::new(false, omc_rules::z_zoom::ZOOM_ONE);
        let chat_entrants = rn.entrants.iter().map(|e| crate::race_chat::ChatEntrant { member: (!e.computer).then_some(e.dpid) }).collect();
        // The session's own limit, not the game's kind: a CP4 relay room runs the classic session, which cuts a line to
        // 81 (chat.js `chatMaxFor`).
        let room_session = net.borrow().game.as_ref().is_some_and(|g| g.session.state().rooms);
        self.chat = Some(crate::race_chat::RaceChat::new(chat_entrants, room_session, &net.borrow()));
        // A network race keeps only what acts at once, and adds the players' commands (ui/net-console.js).
        let all = self.shell.console.registered();
        let kept = crate::net_console::kept(&all);
        for name in all.iter().filter(|n| !kept.contains(n)) {
            self.shell.console.unregister(name);
        }
        crate::net_console::register(&mut self.shell.console, &net);
        self.net = Some(rn);
    }

    /// A frame of the network race: the link's news in, this machine's trucks out, what the others' packets show,
    /// the chat, the results barrier (race.js `netTick`, `netChat`, the end's `exchangeResults`).
    fn net_frame(&mut self, _event_loop: &ActiveEventLoop) {
        let summit = self.request().is_some_and(|r| r.mode == "summit");
        let (Some(rn), Some(run)) = (self.net.as_mut(), self.run.as_ref()) else { return };
        let finishing = self.finish_sent;
        // The session itself (its pings, chat and notices), as the menus pump it between races.
        let strings = self.shell.strings();
        let t = |tag: &str, args: &[String]| strings.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>());
        {
            let catalog = self.menu_race.as_ref().map(|m| m.catalog.clone()).unwrap_or_default();
            let driver = omc_rules::profile::Driver { name: self.names.first().cloned().unwrap_or_default(), garage: omc_rules::profile::default_garage(), last_truck: None, races: 0, wins: 0 };
            let mut random = || 0.5;
            let mut env = crate::net::Env { settings: &self.shell.settings, driver: &driver, catalog: &catalog, race_config: None, t: &t, random: &mut random };
            rn.net.borrow_mut().update(&mut env);
        }
        let f = rn.frame(&run.sim, finishing);
        // A CP4 host's End Race (0x0e 9): no results and no waiting, straight back to the lobby (race.js `cancelled`).
        if f.cancel {
            self.finish_sent = true;
            rn.finish();
            if let Some(fl) = self.menu_flow.as_mut().filter(|fl| fl.exit.is_none()) {
                fl.exit = Some(RaceExit::Leave);
            }
            return;
        }
        let finish = f.finish;
        for e in f.effects {
            use omc_net::net_race::Effect;
            let pos = |i: usize| run.frame.trucks.get(i).map(|t| t.current.pos).unwrap_or_default();
            match e {
                Effect::Horn { truck } => self.audio.horn_of(truck, pos(truck)),
                Effect::Yeehaw { truck } => self.audio.yeehaw_of(truck, pos(truck)),
                Effect::Lights { truck, lamps } => {
                    if let Some(l) = self.lamps.get_mut(truck) {
                        *l = lamps as u8;
                    }
                }
                Effect::Damage { truck, code } => run.sim.send(SimCommand::CrashDamage(crate::truck_damage::CrashCommand::AdoptOne { truck, code })),
                Effect::Gone { truck } => {
                    let Some(e) = rn.entrants.get(truck).cloned() else { continue };
                    if let Some(c) = self.chat.as_mut() {
                        c.left(&e.name, &|tag| strings.tr(tag), &self.shell.settings);
                    }
                    // A racer leaving mid-race does not end the race (CP4's developers,
                    // reply_to_kmaster_online_rooms_5.md Q11: only a machine that loses its own session ends its race).
                    // The truck drives on and is not waited for (race.js `raceEnd.leave`).
                    self.race_end.leave(truck);
                }
            }
        }
        // A Parallel race's wall penalties: this machine's trucks' totals out.
        if let Some((totals, _)) = run.frame.race.as_ref().and_then(|r| r.penalties.as_ref()) {
            rn.send_penalties(totals);
        }
        if finish && !self.finish_sent {
            self.finish_sent = true;
            run.sim.send(SimCommand::Finish);
        }
        // The chat: the session's lines, the pad's wheel, what it sends.
        if let Some(c) = self.chat.as_mut() {
            // An extension mode's teams, by entrant (race.js `teamOf`), for the names' colours and the team channel.
            let state = run.frame.race.as_ref().and_then(|r| r.extension.as_ref());
            c.set_teams((0..rn.entrants.len()).map(|i| omc_rules::extensions::race_loader::extension_team_of(state, i)).collect());
            let net = rn.net.borrow();
            c.pull(&net, &self.shell.settings);
            let driving = !self.paused && self.replay.is_none() && !self.shell.blocks_game_input() && !c.typing;
            let pad = self.pads.pad().map(|p| (p.pressed.clone(), p.axes.to_vec()));
            c.pad(pad.as_ref().map(|(b, a)| (b.as_slice(), a.as_slice())), driving, &self.shell.settings, &t);
            drop(net);
            for o in c.take_out() {
                match o {
                    crate::race_chat::ChatOut::Say { text, to } => {
                        if let Some(g) = rn.net.borrow_mut().game.as_mut() {
                            g.session.chat(&text, to);
                        }
                    }
                    crate::race_chat::ChatOut::Team { text, to } => {
                        if let Some(g) = rn.net.borrow_mut().game.as_mut() {
                            g.session.team_chat(&text, &to);
                        }
                    }
                    crate::race_chat::ChatOut::Quick(text) => {
                        if let Some(g) = rn.net.borrow_mut().game.as_mut() {
                            g.session.quick(&text);
                        }
                    }
                    crate::race_chat::ChatOut::Caption(text) => self.caption = Some((text, Instant::now(), 4.0)),
                    crate::race_chat::ChatOut::Saved => {}
                }
            }
        }
        // The results barrier: every machine's own times for its players (0x18), then the others' put in.
        if self.finish_sent && self.net_results.is_none() {
            if let Some(view) = run.frame.results.clone() {
                if !rn.results_asked {
                    rn.exchange_results(&view, summit);
                    self.caption = Some((format!("{}…", strings.tr("Synchronizing scores")), Instant::now(), 3.0));
                }
                // CP4 beta 0.54 hotfix 4 (CP4_EXE_ANALYSIS.md 21.6 in OpenMTM2): the host cancelled the game while the
                // scores synchronized: no results, back to the lobby (race.js `reported.cancelled`).
                if rn.reported.is_some() && rn.results_cancelled {
                    rn.finish();
                    if let Some(f) = self.menu_flow.as_mut().filter(|f| f.exit.is_none()) {
                        f.exit = Some(RaceExit::Leave);
                    }
                } else if rn.reported.is_some() {
                    let mut v = view;
                    rn.apply_results(&mut v, summit);
                    rn.finish();
                    self.net_results = Some(v);
                }
            }
        }
        // The game ended under the race (the connection lost, removed, the room closed): back to the menus.
        let gone = rn.net.borrow().game.is_none();
        if gone && self.menu_flow.as_ref().is_some_and(|f| f.exit.is_none()) {
            if let Some(f) = self.menu_flow.as_mut() {
                f.exit = Some(RaceExit::Leave);
            }
        }
        // The hidden harness's network race leaves after its time (`net_test`).
        if self.net_test_leave.is_some_and(|at| Instant::now() >= at) && self.menu_flow.as_ref().is_some_and(|f| f.exit.is_none()) {
            self.net_test_leave = None;
            self.exit(RaceExit::Leave);
        }
    }
}

/// The instant replay's hooks (`crate::replay`): race.js `showInstantReplay`, and a replay file played at once.
impl App {
    fn open_replay(&mut self, replay: openphotex::mtm::replay::MtmReplay, slot_models: Vec<usize>, names: Vec<String>, in_race: bool) {
        let r = &self.replay_setup;
        self.audio.open_replay(slot_models.len(), in_race);
        // "Replay effects" (replay.js): dust, tracks and sparks read off the film, and the sun's shadows; off, a replay
        // is drawn as it first was, with neither.
        let replay_fx = omc_rules::visuals::visual_settings(&self.shell.settings).replay;
        if let Some(run) = self.run.as_mut() {
            run.renderer.hold_sun_shadows(!replay_fx);
            // The film's ruts and treads in rings of their own (replay.js: its own `createTireEffects`).
            run.renderer.film_rings(replay_fx);
        }
        let effects = self.effects.as_ref().filter(|_| replay_fx).map(|race| {
            let mut fx = crate::race_effects::RaceEffects::new(race.world.clone(), slot_models.len(), replay.weather as i32, 0x2545_f491_4f6c_dd1d);
            fx.drawn = race.drawn.clone();
            fx
        });
        let classic = self.classic.as_ref().filter(|_| replay_fx).map(|race| crate::classic_effects::ClassicEffects::new(race.world.clone(), race.layers, slot_models.len(), replay.weather as i32, 0x3c6e_f372_fe94_f82b));
        let s = &self.shell.settings;
        // The race's Names mode carries into its instant replay; a replay from the menus starts with none (replay.js
        // `namesMode = 0`).
        let names_mode = if in_race { self.names_mode.unwrap_or(s.names) } else { 0 };
        let o = crate::replay::ReplayOptions {
            stored_view: s.view,
            names_mode,
            truck_names: self.race_hud.race.truck_names.clone(),
            course: self.straights.clone(),
            course_open: self.race_hud.race.open,
            fly_controls: s.fly_controls,
            chase_fov: Some(s.chase_fov),
            strings: self.shell.strings(),
        };
        let mut view = crate::replay::ReplayView::new(replay, slot_models, names, &r.boxes, &r.gates, self.rig.clone(), self.world_ft, in_race, o);
        view.effects = effects;
        view.classic = classic;
        view.opened();
        self.replay = Some(view);
    }

    /// The replay closed (Escape, Close): back to the paused race, to the menus, or out.
    fn close_replay(&mut self, event_loop: &ActiveEventLoop) {
        let Some(v) = self.replay.take() else { return };
        let in_race = v.in_race;
        self.audio.close_replay(in_race);
        // The film's ruts and treads had rings of their own: they go, and the race's are drawn again as they were
        // (replay.js draws the film in a scene of its own).
        if let Some(run) = self.run.as_mut() {
            run.renderer.hold_sun_shadows(false);
            run.renderer.film_rings(false);
        }
        if !in_race {
            // A replay from the menus goes back to them; one from the command line quits.
            match self.menu_flow.as_mut() {
                Some(f) => f.left = true,
                None => event_loop.exit(),
            }
        }
    }

    /// What a key or a control of the replay leaves the app to do.
    fn replay_result(&mut self, r: crate::replay::KeyResult, event_loop: &ActiveEventLoop) {
        use crate::replay::KeyResult as K;
        match r {
            K::Handled => {}
            K::Close => self.close_replay(event_loop),
            K::Fps => {
                self.shell.settings.fps_counter = !self.shell.settings.fps_counter;
                let on = self.shell.settings.fps_counter;
                if let Some(ui) = self.shell.ui.as_mut() {
                    ui.fps.set_visible(on);
                }
                self.save_settings();
            }
            K::FreeLook(on) => {
                self.shell.settings.replay_free_look = on;
                self.save_settings();
            }
            K::FlyScheme(scheme) => {
                self.shell.settings.fly_controls = scheme;
                self.save_settings();
            }
        }
    }

    /// A replay file given on the command line plays at once over the paused session; its end quits.
    fn open_replay_file(&mut self) {
        if let Some(f) = self.replay_setup.file.take() {
            self.set_paused(true);
            self.open_replay(f.replay, f.slot_models, f.names, false);
        }
    }

    /// A key for the replay; true when it took it.
    fn replay_key(&mut self, key: crate::replay::ReplayKey, event_loop: &ActiveEventLoop) -> bool {
        let Some(v) = self.replay.as_mut() else { return false };
        let r = v.on_key(key);
        self.replay_result(r, event_loop);
        true
    }

    /// The replay's frame in place of the race's; true when it drew one. Its controls' bar is drawn in the panels' egui
    /// pass, over the picture (replay.js `controls`).
    fn replay_frame(&mut self, dt: f64, time_s: f64, event_loop: &ActiveEventLoop) -> bool {
        let (Some(v), Some(run)) = (self.replay.as_mut(), self.run.as_mut()) else { return false };
        run.renderer.draw_offscreen = self.args.hidden();
        // The toggleable FPS counter, in the top right, as the race's (replay.js `fpsCounter`).
        if let Some(ui) = self.shell.ui.as_mut() {
            if ui.fps.visible() != self.shell.settings.fps_counter {
                ui.fps.set_visible(self.shell.settings.fps_counter);
            }
            ui.fps.update(self.counted_dt, self.launched.elapsed().as_secs_f64() * 1000.0);
            ui.race_frame = true;
        }
        // A replay draws the mode's dressing and nothing that runs (replay.js: `createExtensionScene` without `update`).
        if let Some(rs) = self.race_scene.as_ref() {
            run.renderer.upload_extension_scene(&rs.still_frame());
        }
        let scene = crate::replay::ReplayScene {
            renderer: &mut run.renderer,
            terrain: self.terrain.as_ref(),
            ground: self.ground.as_deref(),
            seats: &self.seats,
            straights: &self.straights,
            surfaces: self.surface_models.as_deref(),
            weather: self.weather,
            sky_average: self.sky_average,
            ambience: self.ambience.as_ref(),
            backdrops: self.args.backdrops,
            time_s,
            trucks: &self.truck_models,
            lamps: &self.looks.truck_lamps,
            glows: &self.looks.truck_glows,
            beacons: &self.looks.truck_beacons,
            flags: crate::race_effects::Flags::of(&self.shell.settings),
            rich_lamps: self.shell.settings.truck_lamps.then(|| crate::race_looks::RichLamps::in_weather(self.weather)),
            ground_down: self.ground_clock.down,
            fx_ground: crate::race_effects::GroundState { snow_down: self.ground_clock.down, wet: self.ground_clock.wet, filled: self.ground_clock.filled },
            free_look: self.shell.settings.replay_free_look,
        };
        self.bodies_lent = true;
        // Over the picture: the names, the caption and the version mark (`race_hud::replay_layer`), then the panels'
        // egui pass with the controls' bar.
        let (shell, pads, race_hud, window) = (&mut self.shell, &mut self.pads, &self.race_hud, &run.window);
        let strings = shell.strings();
        let ppp = window.scale_factor();
        let mut bar = crate::replay_bar::BarOut::default();
        let mut actions = Vec::new();
        let film = v.frame(dt, scene, |renderer, hud, o| {
            let size = renderer.size();
            race_hud.replay_layer(
                hud,
                crate::race_hud::ReplayLayer {
                    settings: &shell.settings,
                    size: [size.0 as f64, size.1 as f64],
                    ppp,
                    dt,
                    camera: o.camera,
                    trucks: &o.trucks,
                    watched: o.watched,
                    view: o.view,
                    flying: o.flying,
                    names_mode: o.names_mode,
                    caption: o.caption,
                    said: o.said,
                    keys: &o.keys,
                    bar_height: o.bar_height,
                },
            );
            actions = shell.frame_with(window, renderer, pads, hud, |ctx| bar = crate::replay_bar::show(ctx, &strings, &o.bar));
        });
        v.bar_height = bar.height as f64;
        // The film's sound (`crate::replay::ReplayAudio::hear`).
        self.audio.hear_replay(&film);
        // Driving the replay, no egui widget keeps the focus: its keys go to the window (replay.js blurs its box).
        if !self.shell.blocks_game_input() {
            if let Some(run) = self.run.as_ref() {
                run.renderer.egui_context().memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
        }
        self.after_panels(actions, None, None);
        for a in bar.actions {
            let Some(v) = self.replay.as_mut() else { break };
            let r = v.act(a);
            self.replay_result(r, event_loop);
        }
        true
    }
}

/// The game shell's side of the race: the pause menu, the console's desk, GOLD, a watched race's free camera, Save
/// race (race.js `setPaused`, `pauseMenu`, `commands`, `createGoldMode`, `flyer`, `saveRace`).
impl App {
    /// The cockpit view's state as drawn (race.js `dashMode`): the stored G state, or with no MTM2 dashboard for the
    /// player's vehicle at least 1 (the gauges).
    fn dash_mode(&self) -> u32 {
        let m = cockpit_mode(&self.shell.settings);
        if self.full_cockpit { m } else { m.max(1) }
    }

    /// Whether the mouse turns and zooms the race camera (race.js `lookFree`): not in a pause, nor while a panel
    /// (Options, the console) holds the game's input.
    fn look_free(&self) -> bool {
        !self.paused && !self.shell.blocks_game_input()
    }

    fn fly_by(&self) -> bool {
        self.menu_flow.as_ref().is_some_and(|f| f.fly_by)
    }

    fn request(&self) -> Option<&omc_ui::bitmap::context::RaceRequest> {
        self.menu_flow.as_ref().and_then(|f| f.request.as_ref())
    }

    /// Leave and watch is offered with others to watch (`canLeave`).
    /// In the default mode, Race & Rumble or a mode whose players watch on when out (Combat); not a mode driven alone.
    fn can_leave(&self) -> bool {
        let mode_ok = self.mode.as_ref().is_none_or(|m| m.manifest.watch_when_out || (m.manifest.keeps_race && !omc_rules::extensions::solo_extension(Some(m.manifest))));
        mode_ok && self.request().is_some_and(|r| !r.spectator && !r.demo && !r.free_roam && !r.opponents.is_empty())
    }

    /// Save race: a single-player Circuit, Rally or Summit Rumble in the default mode (`canSave`).
    fn can_save(&self) -> bool {
        let Some(r) = self.request() else { return false };
        let track = self.menu_race.as_ref().and_then(|m| m.catalog.track(&r.track));
        !r.demo && !r.spectator && !r.free_roam && !r.tournament && r.drag.is_none() && track.is_some_and(|t| ["circuit", "rally", "summit"].contains(&t.race_type.as_str()))
    }

    /// A single-player race's chat box each frame (ui/race-chat.js's loop): the pad's quick-message wheel, whose lines
    /// only the player sees. A network race's box runs in `net_frame`.
    fn solo_chat_frame(&mut self) {
        let driving = self.pad_driving();
        let pad = self.pads.pad().map(|p| (p.pressed.clone(), p.axes.to_vec()));
        let Some(c) = self.chat.as_mut().filter(|c| c.is_local()) else { return };
        let strings = self.shell.strings();
        let t = |tag: &str, args: &[String]| strings.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>());
        let driving = driving && !c.typing;
        c.pad(pad.as_ref().map(|(b, a)| (b.as_slice(), a.as_slice())), driving, &self.shell.settings, &t);
        // Nothing is sent anywhere; the muted list is kept as the box's pass hands it back.
        c.take_out();
    }

    /// The race is driven, for the pad (race.js `padDriving`): not paused, no replay, no menu or chat over it.
    fn pad_driving(&self) -> bool {
        !self.paused && self.replay.is_none() && !self.shell.blocks_game_input()
    }

    /// The race's buttons as its keys (ui/gamepad-nav.js, the `driving()` loop): while the race is driven, each bound
    /// button presses and lets go of its action's first key (Y Helicopter, X Camera, A Dashboard, B Map, Start Pause,
    /// D-pad up Drive Mode by default). Otherwise the keys it holds are let go, and on the instant replay B is Escape.
    fn pad_race_keys(&mut self, driving: bool, event_loop: &ActiveEventLoop) {
        use omc_rules::input::pad_bindings::{pad, pad_key_changes, PAD_CAMERA_ACTIONS};
        let captured = self.shell.ui.as_ref().is_some_and(|u| u.pad_captured());
        let Some(now) = self.pads.pad().map(|p| p.pressed.clone()) else {
            self.pad_prev.clear();
            return;
        };
        if captured {
            self.pad_prev = now;
            return;
        }
        if driving {
            for (action, down) in pad_key_changes(&self.pad_settings.bindings, &self.pad_prev, &now) {
                if PAD_CAMERA_ACTIONS.contains(&action) {
                    // Continuous controls are read from the pad each frame. Only the discrete actions need edges.
                    if down && !self.chat.as_ref().is_some_and(|c| c.typing) && self.prompt.is_none() {
                        match action {
                            "recenterCamera" => self.rig.recenter_camera(),
                            "viewForward" => self.rig.press_direction(false),
                            "viewBackward" => self.rig.press_direction(true),
                            _ => {}
                        }
                    }
                    continue;
                }
                if action == "toggleMirror" {
                    if down && !self.chat.as_ref().is_some_and(|c| c.typing) && self.prompt.is_none() {
                        self.toggle_rearview_mirror();
                    }
                    continue;
                }
                let Some(code) = self.keyboard.bindings().keys(action).first().cloned() else { continue };
                if down {
                    self.pad_held_keys.push(code.clone());
                } else {
                    self.pad_held_keys.retain(|c| *c != code);
                }
                self.on_key_named(code, down, false, event_loop);
            }
        } else {
            for code in std::mem::take(&mut self.pad_held_keys) {
                self.on_key_named(code, false, false, event_loop);
            }
            let edge = |i: usize| now.get(i).copied().unwrap_or(false) && !self.pad_prev.get(i).copied().unwrap_or(false);
            if self.replay.is_some() && edge(pad::B) {
                self.on_key_named("Escape".into(), true, false, event_loop);
                self.on_key_named("Escape".into(), false, false, event_loop);
            }
        }
        self.pad_prev = now;
    }

    fn pause_buttons(&self) -> crate::pause_menu::PauseButtons {
        let flow = self.menu_flow.as_ref();
        crate::pause_menu::PauseButtons {
            // A network race cannot start again on one machine.
            restart: flow.is_some_and(|f| f.request.is_some()) && self.net.is_none(),
            save: self.can_save() && self.net.is_none(),
            console: !flow.is_some_and(|f| f.demo),
            results: self.watched_over,
            leave: self.can_leave() && !self.leave_used,
            fly_by: self.fly_by(),
        }
    }

    /// The gamepad on the pause menu (ui/gamepad-nav.js `menuPress`, `direction`): the stick and the d-pad move the
    /// focus, A presses, B (the race's Escape) and Start resume. Polled while driving too, its presses dropped.
    fn pause_pad_frame(&mut self, buttons: &crate::pause_menu::PauseButtons) {
        use omc_ui::bitmap::nav::{Dir, NavPress};
        let now = self.launched.elapsed().as_secs_f64() * 1e3;
        let captured = self.shell.ui.as_ref().is_some_and(|u| u.pad_captured());
        let Some(p) = self.pads.pad().filter(|_| !captured) else {
            self.pause_pad.reset();
            return;
        };
        let presses = self.pause_pad.poll(&p.pressed, [p.axes[0], p.axes[1]], now);
        if !self.paused || self.replay.is_some() || self.shell.console.is_open() || self.shell.blocks_game_input() {
            return;
        }
        for press in presses {
            match press {
                NavPress::Move(Dir::Up) => {
                    self.pause_menu.key("ArrowUp", buttons);
                }
                NavPress::Move(Dir::Down) => {
                    self.pause_menu.key("ArrowDown", buttons);
                }
                NavPress::Accept => {
                    if let Some(a) = self.pause_menu.key("Enter", buttons) {
                        self.pause_action(a);
                        return;
                    }
                }
                NavPress::Back | NavPress::Start => {
                    self.set_paused(false);
                    return;
                }
                _ => {}
            }
        }
    }

    /// A pause menu button.
    fn pause_action(&mut self, a: crate::pause_menu::PauseAction) {
        use crate::pause_menu::PauseAction as P;
        match a {
            P::Resume => self.set_paused(false),
            // A loaded race starts again from its start, not from where it was saved.
            P::Restart => {
                if let Some(r) = self.request().cloned() {
                    self.exit(RaceExit::Restart(Box::new(r), None));
                }
            }
            P::InstantReplay => self.show_instant_replay(),
            P::SaveRace => self.save_race(),
            P::Console => self.shell.console.set_open(true),
            P::Options => {
                let Some(r) = self.run.as_ref() else { return };
                let adapter = r.renderer.adapter_name().to_string();
                let settings = self.shell.settings.clone();
                if let Some(ui) = self.shell.ui.as_mut() {
                    ui.open_options(&r.window, &mut self.pads, &adapter, &settings, None, None, true);
                }
            }
            P::Results => {
                self.set_paused(false);
                self.end_race();
            }
            P::LeaveAndWatch => {
                self.leave_used = true;
                // Combat wrecks the truck out of the fight (its own "quit": the race is watched once it is out);
                // anywhere else the truck races on under the full autopilot.
                let quit = self.mode.as_ref().is_some_and(|m| m.manifest.watch_when_out);
                self.mode_action = Some(if quit { "quit" } else { "leave" }.into());
                self.left_race = !quit;
                self.set_paused(false);
                if self.left_race && !self.watching {
                    self.start_watching();
                }
            }
            P::EndRace => self.exit(RaceExit::Leave),
        }
    }

    /// The race left for the menus another way than its end; a race without the menus quits.
    fn exit(&mut self, e: RaceExit) {
        self.set_paused(false);
        // Time Attack: leaving banks the best lap driven to the Hall of Fame (race.js `leave`, `bankTimeAttack`).
        if let (RaceExit::Leave, Some(m)) = (&e, self.mode.as_mut()) {
            self.banked = m.bank(&crate::storage::iso_now()[..10]);
        }
        // Leaving a network race (race.js `leave`): our truck goes to the autopilot everywhere, then the lobby.
        if let (RaceExit::Leave, Some(n)) = (&e, self.net.as_mut()) {
            n.leave();
        }
        match self.menu_flow.as_mut() {
            Some(f) => f.exit = Some(e),
            None => self.quit_requested = true,
        }
    }

    /// The pause menu's instant replay: up to the last hour, over the paused race (`showInstantReplay`).
    fn show_instant_replay(&mut self) {
        let taken = self.run.as_ref().and_then(|r| crate::replay::take_replay(&r.sim, Some(crate::replay::INSTANT_REPLAY_S)));
        match taken {
            Some(replay) if !replay.records.is_empty() => self.open_replay(replay, self.slot_models.clone(), self.names.clone(), true),
            _ => self.flash(self.t("There is no replay to show.")),
        }
    }

    /// The player is out of the race (Leave and watch): the race is watched to its end (`startWatching`).
    fn start_watching(&mut self) {
        self.watching = true;
        let summit = self.request().is_some_and(|r| r.mode == "summit") || self.own_race_mode();
        self.race_end = RaceEnd::new(summit, true, Vec::new());
        self.rig.view = 4;
        let running = self.run.as_ref().and_then(|r| r.frame.race.as_ref()).map(|race| {
            let out = |i: usize| omc_rules::extensions::race_loader::extension_truck_out(race.extension.as_ref(), i);
            let mut v: Vec<(u32, usize)> = race.trucks.iter().enumerate().filter(|(i, _)| *i != 0 && !out(*i)).map(|(i, t)| (t.place, i)).collect();
            v.sort();
            v
        });
        if let Some(&(_, i)) = running.as_ref().and_then(|v| v.first()) {
            self.watch_truck(i as i64);
        }
    }

    /// The camera on a truck of a watched race (`watch`).
    fn watch_truck(&mut self, index: i64) {
        let n = self.truck_count.max(1) as i64;
        self.rig.target = (((index % n) + n) % n) as usize;
        let entrant = self.desk.borrow().entrants.get(self.rig.target).cloned();
        let (file, driver) = entrant.unwrap_or_else(|| (String::new(), self.names.get(self.rig.target).cloned().unwrap_or_default()));
        let truck = self.menu_race.as_ref().map(|m| m.catalog.truck_name(&file)).unwrap_or(file);
        self.flash_for(self.shell.strings().t("Watching <<1>> (<<2>>)", &[&truck, &driver]), 2.0);
    }

    /// The free camera on or off in a watched race: it starts where the race's camera is (`setFlying`).
    fn set_flying(&mut self, on: bool) {
        let (pos, fwd) = self.last_camera;
        let Some(f) = self.flyer.as_mut() else { return };
        if f.enabled() == on {
            return;
        }
        if on {
            f.place(pos, Some(fwd[0].atan2(fwd[2])), Some(fwd[1].clamp(-1.0, 1.0).asin()));
            f.set_enabled(true);
            f.show_list(true);
            let c = f.announce();
            self.flash_for(c.text, c.seconds);
        } else {
            f.set_enabled(false);
        }
    }

    /// Each view's tilt and wheel zoom, when the keys or the wheel changed them, kept for the next races and games:
    /// written once they rest `KEEP_CAMERA_S` (race.js `zoomSave`, 400 ms), or at once with `now` (the race's end).
    /// True when `now` left something for the caller to write.
    fn keep_camera(&mut self, now: bool) -> bool {
        if let Some((tilts, zooms)) = self.rig.take_kept() {
            self.shell.settings.camera_tilt = crate::race_settings::stored_by_view(&tilts);
            self.shell.settings.camera_zoom = crate::race_settings::stored_by_view(&zooms);
            self.shell.settings.camera_turn = crate::race_settings::stored_by_view(self.rig.kept_turns());
            self.camera_save_at = Some(Instant::now() + std::time::Duration::from_secs_f64(KEEP_CAMERA_S));
        }
        if !self.camera_save_at.is_some_and(|at| now || Instant::now() >= at) {
            return false;
        }
        self.camera_save_at = None;
        if !now {
            self.save_settings();
        }
        now
    }

    /// GOLD's asks of the race.
    fn gold_acts(&mut self, acts: Vec<crate::gold::GoldAct>) {
        use crate::gold::GoldAct;
        for a in acts {
            match a {
                GoldAct::Weather(w) => self.set_weather(w),
                GoldAct::LoadSit => self.prompt = Some(self.desk.borrow().track_file.clone()),
                GoldAct::Screenshot => self.shot = Some(self.gold.next_shot()),
                GoldAct::CollisionBoxes => {
                    if let Some(mode) = self.run.as_mut().and_then(|r| r.renderer.cycle_collision_overlay(&self.collision_boxes)) {
                        self.flash(format!("Collision boxes: {mode}"));
                    }
                }
                GoldAct::KeepZoom(z) => {
                    self.shell.settings.z_mode_zoom = z;
                    self.save_settings();
                }
            }
        }
    }

    /// The weather now (`setWeather`): the grip in the session, the fog and the light here. The sky's art, the rain and
    /// snow and the sound's range come with the enhanced graphics (Phase 5).
    fn set_weather(&mut self, w: i32) {
        self.weather = w;
        // GOLD's weather: snow that comes on during a race starts from nothing, and goes when the weather changes again.
        self.ground_clock.set(w, false);
        self.lightning.set((self.weather_random)());
        // The weather's sky art, and the haze of its colour (race.js `updateSky`).
        if let (Some((vfs, source)), Some(r)) = (self.sky_source.as_ref(), self.run.as_mut()) {
            if let Some(t) = omc_assets::track::weather_sky(vfs, source, w) {
                let sky = omc_render::Sky { width: t.width, height: t.height, cap_color: crate::track_scene::sky_cap(t.width, t.height, &t.rgba), rgba: t.rgba, flat: None };
                self.sky_average = omc_render::fog::sky_average(&sky.rgba);
                r.renderer.set_sky(&sky);
            }
        }
        // A weather that lights the lamps lights the classic ground and the game's pools (weather-scene.js `set`): the
        // race's pipelines with the pools, built ahead where GOLD mode came on (`prepare_weather_change`).
        if let Some(r) = self.run.as_mut() {
            r.renderer.light_weather(w);
        }
        if let Some(fx) = self.effects.as_mut() {
            fx.set_weather(w);
        }
        if let Some(fx) = self.classic.as_mut() {
            fx.set_weather(w);
        }
        if let Some(r) = &self.run {
            r.sim.send(SimCommand::Command(Command::Weather(w)));
        }
    }

    /// The desk's facts that hold for the whole race.
    fn update_desk_static(&mut self) {
        let mut d = self.desk.borrow_mut();
        d.track_name = self.name.clone();
        d.weather = self.weather;
        d.backdrops = self.shell.settings.backdrops;
        d.look = self.shell.settings.look.as_str().to_string();
        d.grid_slots = self.truck_count.max(8);
        d.physics_setting = self.shell.settings.physics.as_str().to_string();
        if let (Some(m), Some(r)) = (self.menu_race.as_ref(), self.menu_flow.as_ref().and_then(|f| f.request.as_ref())) {
            if let Some(t) = m.catalog.track(&r.track) {
                d.track_file = t.file.clone();
                d.game = if t.game.is_empty() { "MTM2".into() } else { t.game.clone() };
                d.track_type = t.type_label.clone().unwrap_or_else(|| t.race_type.clone());
                d.weather_mask = t.weather_mask;
                d.free_roam_only = t.free_roam_only;
                d.summit = t.race_type == "summit";
                d.physics = omc_rules::settings::resolve_physics(self.shell.settings.physics, Some(&r.truck), Some(&t.game)).as_str().to_string();
            }
        }
    }

    /// The desk's live facts (`summary`, `info`), every frame: the console's banner is made the moment it opens, before
    /// that frame's update, so facts kept only while it was open greeted with X:0 Y:0 Z:0 and "free roam".
    fn update_desk(&mut self) {
        let Ok(mut d) = self.desk.try_borrow_mut() else { return };
        d.flying = self.flyer.as_ref().is_some_and(|f| f.enabled());
        d.watched = self.rig.target;
        d.finishing = self.finish_sent;
        d.weather = self.weather;
        // A fly-by has no truck: the position is the camera's, and the controls may have changed (C).
        if self.menu_flow.as_ref().is_some_and(|f| f.fly_by) {
            if let Some(f) = self.flyer.as_ref() {
                d.pos = f.camera().pos;
                d.fly_scheme = Some(f.scheme());
            }
            return;
        }
        let Some(r) = self.run.as_ref() else { return };
        let f = &r.frame;
        if let Some(t) = f.trucks.first() {
            d.pos = t.current.pos;
            d.speed_ft = t.speed;
            d.gear = t.gear;
            d.heading_deg = (t.yaw.to_degrees() + 360.0) % 360.0;
        }
        d.rpm = f.player_sound.as_ref().map(|s| s.rpm).unwrap_or(0.0);
        d.clock = f.race.as_ref().map(|r| r.clock).unwrap_or(f.time);
        let me = f.race.as_ref().and_then(|r| r.trucks.first().map(|t| (t, r.trucks.len(), r.laps)));
        d.lap = f.race.as_ref().filter(|_| !self.request().is_some_and(|q| q.free_roam)).map(|r| (r.trucks.first().map(|t| t.lap.max(1)).unwrap_or(1), r.laps));
        d.place = me.map(|(t, n, _)| (t.place as usize, n));
        d.checkpoint = me.map(|(t, _, _)| (t.checkpoint + 1, self.checkpoints));
    }

    /// After the panels' pass: their actions, the pause menu's pick, the prompt's answer and the console's requests.
    fn after_panels(&mut self, actions: Vec<omc_ui::panels::PanelAction>, picked: Option<crate::pause_menu::PauseAction>, load_sit: Option<Option<String>>) {
        // The jukebox dialog's buttons, and what it shows next frame (`menu_sound`).
        crate::menu_sound::race_jukebox(&mut self.shell, self.audio.sound.as_mut(), &actions);
        for a in actions {
            if let omc_ui::panels::PanelAction::Use(_) = a {
                // Apply input changes immediately, without recreating the race or camera.
                self.keyboard = KeyboardInput::new(Some(&self.shell.settings.bindings));
                self.pad_settings.bindings = omc_rules::input::pad_bindings::merge_pad_bindings(Some(&self.shell.settings.pad_bindings));
                self.pad_held_keys.clear();
                self.rig.look.options.enabled = self.shell.settings.free_look;
                self.rig.settings.look.enabled = self.shell.settings.free_look;
                // Apply the camera-selection list on Save too; the next V/number key uses the newly selected system.
                // Menu races carry the system in args, so keep that snapshot in sync with the saved options.
                if self.menu_flow.is_some() {
                    self.args.camera_system = self.shell.settings.camera_system_id().to_string();
                }
                let system = self.camera_system_override().unwrap_or(self.shell.settings.camera_system_id()).to_string();
                self.rig.settings.camera_system = system;
                self.rig.settings.short_view_cycle = self.shell.settings.short_view_cycle.then(|| self.shell.settings.short_views.clone());
                self.last_cursor = None;
                self.mouse_held = 0;
                if let Some(f) = self.flyer.as_mut() {
                    f.mouse_up();
                }
                if let Some(v) = self.replay.as_mut() {
                    v.set_mouse_camera_enabled(self.shell.settings.free_look);
                }
                // The sound sliders take effect at once; other race settings still apply to the next race.
                let on = self.shell.settings.fps_counter;
                if let Some(ui) = self.shell.ui.as_mut() {
                    ui.fps.set_visible(on);
                }
            }
        }
        if let Some(a) = picked {
            self.pause_action(a);
        }
        if let Some(answer) = load_sit {
            self.prompt = None;
            if let Some(name) = answer.filter(|n| !n.trim().is_empty()) {
                let said = crate::race_console::load_track_by_name(&mut self.desk.borrow_mut(), &name);
                let (Ok(s) | Err(s)) = said;
                self.flash(s);
            }
        }
        let requests = std::mem::take(&mut self.desk.borrow_mut().requests);
        use crate::race_console::DeskRequest as D;
        for r in requests {
            match r {
                D::Restart(req, overlap) => self.exit(RaceExit::Restart(req, overlap)),
                D::Weather(w) => self.set_weather(w),
                D::Finish => self.end_race(),
                D::Quit => self.exit(RaceExit::Leave),
                D::CloseConsole => self.shell.console.set_open(false),
                D::Fly(on) => self.set_flying(on),
                D::Watch(i) => self.watch_truck(i as i64),
                D::Tourney(i) => self.exit(RaceExit::Tourney(i)),
                D::Follow(on) => {
                    if let Some(f) = self.flyer.as_mut() {
                        let (now, c) = f.set_following(on);
                        let said = if now == on { c.text } else { "This track has no course to follow.".into() };
                        self.shell.console.say(&said);
                    }
                }
                D::Scheme(s) => {
                    self.shell.settings.fly_controls = s;
                    self.save_settings();
                    if let Some(f) = self.flyer.as_mut() {
                        f.set_scheme(s);
                    }
                }
                D::FlyBy(track, weather, overlap) => self.exit(RaceExit::FlyBy(track, weather, overlap)),
                D::Camera(c) => self.camera_request(c),
            }
        }
    }

    /// Save race (`saveRace`): Monster Truck Madness 2's saved game of the race as it is now, to a file the player
    /// picks (the page's download).
    fn save_race(&mut self) {
        let said = self.saved_race_bytes().and_then(|(bytes, name)| {
            if self.args.hidden() {
                return Err("no file dialog in a hidden run".into());
            }
            let Some(path) = rfd::FileDialog::new().set_title(self.t("Save race")).set_file_name(&name).add_filter("Monster Truck Madness 2 saved race", &["mtm"]).save_file() else { return Ok(None) };
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Some(()))
        });
        match said {
            Ok(Some(())) => self.flash(self.t("Race saved")),
            Ok(None) => {}
            Err(e) => {
                let text = self.shell.strings().t("The race could not be saved: <<1>>", &[&e]);
                self.flash_for(text, 5.0);
            }
        }
    }

    fn saved_race_bytes(&self) -> Result<(Vec<u8>, String), String> {
        let not = || self.t("This race cannot be saved.");
        let (Some(m), Some(req), Some(run)) = (self.menu_race.as_ref(), self.request(), self.run.as_ref()) else { return Err(not()) };
        let track = m.catalog.track(&req.track).ok_or_else(not)?;
        let sit_text = m.built.sit_text.as_deref().ok_or_else(not)?;
        let saved = match run.sim.ask(Command::SavedRace) {
            Some(omc_sim::session::CommandResult::Saved(s)) => (*s).ok_or_else(not)?,
            _ => return Err(not()),
        };
        let state = crate::saved_races::from_sim(&saved);
        // Each truck's crash code (race.js `crash.code(i)`).
        let codes = self.run.as_ref().map(|r| r.frame.damage.iter().map(|d| d.code).collect::<Vec<u32>>()).unwrap_or_default();
        let damage: Vec<u32> = (0..m.built.entrants.len()).map(|i| codes.get(i).copied().unwrap_or(0)).collect();
        let bytes = omc_rules::saved_race::saved_game_bytes(&omc_rules::saved_race::SaveRace {
            track,
            tracks: &m.catalog.tracks,
            laps: m.built.laps,
            weather: self.weather.max(0) as u32,
            entrants: &m.built.entrants,
            setup: req.setup.as_ref(),
            saved: &state,
            damage: &damage,
            sit_text,
        })?;
        let stem = track.file.rsplit_once('.').map(|(s, _)| s).unwrap_or(&track.file).to_string();
        Ok((bytes, format!("{stem}.mtm")))
    }
}

/// Options' frame rate limit for every screen the window draws (render/frame-limit.js, kept as render/xr/xr-host.js
/// keeps it): a frame is asked for only once it is due, the loop sleeping until then (`nextDelay`), and a redraw that
/// comes early is not drawn (`limiter.take`). With V-sync on the present still waits for the display's refresh.
#[derive(Default)]
pub(crate) struct FramePacer {
    limiter: omc_rules::frame_limit::FrameLimiter,
    /// When a hidden window is next asked for a frame.
    retry: Option<Instant>,
}

/// How often a hidden window is asked whether it shows again (OMC only: the browser stops drawing a hidden tab).
const HIDDEN_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

impl FramePacer {
    fn now_ms(launched: Instant) -> f64 {
        launched.elapsed().as_secs_f64() * 1e3
    }

    /// `about_to_wait`: the next frame asked for now, or the loop asleep until it is due.
    pub(crate) fn ask(&mut self, interval_ms: f64, launched: Instant, event_loop: &ActiveEventLoop, window: &winit::window::Window, hidden: bool) {
        // The window gives no picture (behind others, minimised): try again every HIDDEN_RETRY, not in a busy loop.
        if hidden {
            let now = Instant::now();
            let due = *self.retry.get_or_insert(now);
            if now < due {
                event_loop.set_control_flow(ControlFlow::WaitUntil(due));
                return;
            }
            self.retry = Some(now + HIDDEN_RETRY);
            event_loop.set_control_flow(ControlFlow::WaitUntil(now + HIDDEN_RETRY));
            window.request_redraw();
            return;
        }
        self.retry = None;
        if interval_ms > 0.0 {
            // Woken WAKE_EARLY_MS before the frame is due, not 1 ms: the run loop's timer wakes late by a few ms.
            let delay = omc_rules::frame_limit::sleep_ms(self.limiter.wait(Self::now_ms(launched)));
            if delay > 0.0 {
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + std::time::Duration::from_secs_f64(delay / 1e3)));
                return;
            }
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        window.request_redraw();
    }

    /// The next frame is due at once (idle menus woken: `screens::MenuIdle`).
    pub(crate) fn reset(&mut self) {
        self.limiter.reset();
    }

    /// Whether a redraw asked for now is drawn.
    pub(crate) fn take(&mut self, interval_ms: f64, launched: Instant) -> bool {
        self.limiter.take(Self::now_ms(launched), interval_ms)
    }
}

/// The frame rate limit's interval in ms (0 none): Options' (`limitIntervalMs`), none for the perf harness (`--bench`).
pub(crate) fn limit_ms(args: &Args, settings: &omc_rules::settings::Settings) -> f64 {
    if args.bench.is_some() {
        // A measured run is drawn as fast as it can be, or paced at `OMC_BENCH_FPS` frames a second (a dev switch: a
        // display's pace without a window, for the frame pacing's measures).
        return std::env::var("OMC_BENCH_FPS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|f| *f > 0.0).map_or(0.0, |f| 1000.0 / f);
    }
    omc_rules::frame_limit::limit_interval_ms(settings)
}

/// Custom Patch: combine the user's explicit limit with a V-sync pacing ceiling at the current monitor's refresh.
/// Hidden render/benchmark jobs have no display to synchronize to. If the visible window's refresh is unknown,
/// use 60 Hz until the OS supplies a valid value. The actual FIFO present mode remains enabled separately.
pub(crate) fn display_limit_ms(args: &Args, settings: &omc_rules::settings::Settings, refresh_hz: Option<f64>) -> f64 {
    let limit = limit_ms(args, settings);
    if args.hidden() || !wanted_vsync(args.vsync, args.bench.is_some(), settings.vsync) {
        return limit;
    }
    let hz = refresh_hz.filter(|hz| hz.is_finite() && *hz > 0.0).unwrap_or(60.0);
    limit.max(1000.0 / hz)
}

/// The menus' highest frame rate (user, 2026-11-28): a menu screen has nothing that needs more, and an uncapped one
/// keeps a GPU busy for nothing.
pub(crate) const MENU_FPS_MAX: f64 = 75.0;

/// The menus respect the lowest of the display ceiling (if V-sync is on), the explicit limit, and MENU_FPS_MAX.
pub(crate) fn menu_limit_ms(args: &Args, settings: &omc_rules::settings::Settings, refresh_hz: Option<f64>) -> f64 {
    display_limit_ms(args, settings, refresh_hz).max(1000.0 / MENU_FPS_MAX)
}

/// The window's display refresh rate, Hz, when the system says it.
pub(crate) fn refresh_hz(window: &winit::window::Window) -> Option<f64> {
    window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).map(|mhz| mhz as f64 / 1000.0)
}

/// V-sync as the frame asks for it: the command line's `--vsync on|off` when given, else off for the perf harness
/// (`--bench`), else Options, Display, V-sync (app/settings.js `vsync`, on by default).
pub(crate) fn wanted_vsync(cli: Option<bool>, bench: bool, setting: bool) -> bool {
    cli.unwrap_or(!bench && setting)
}

/// A physical key as the bindings name it: the W3C `KeyboardEvent.code` (game/input/bindings.js), which winit's
/// `KeyCode` variants follow ("KeyW", "ArrowUp", "PageUp").
pub(crate) fn key_code_name(code: KeyCode) -> String {
    format!("{code:?}")
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn the_first_window_is_a_share_of_the_screen_in_points() {
        // A 14" MacBook Pro's 1512 x 982 points: 1134 x 638, not 1280 x 720 pixels (640 x 360 points).
        assert_eq!(start_size(Some((1512.0, 982.0))), (1134.0, 638.0));
        // A 1920 x 1080 screen at 100%: 1440 x 810.
        assert_eq!(start_size(Some((1920.0, 1080.0))), (1440.0, 810.0));
        // A small screen: the floor, inside the screen.
        assert_eq!(start_size(Some((1024.0, 600.0))), (960.0, 540.0));
        assert_eq!(start_size(Some((800.0, 480.0))), (800.0, 450.0));
        assert_eq!(start_size(None), (1280.0, 720.0));
    }

    #[test]
    fn the_menus_run_at_75_at_most_or_the_lower_limit() {
        let args = crate::cli::parse(std::iter::empty()).unwrap();
        let mut s = omc_rules::settings::Settings::default();
        let cap = 1000.0 / 75.0;
        s.vsync = false;
        assert!((menu_limit_ms(&args, &s, Some(144.0)) - cap).abs() < 1e-9);
        assert!((menu_limit_ms(&args, &s, None) - cap).abs() < 1e-9);
        // V-sync on a 60 or 75 Hz display: the software ceiling backs up FIFO.
        s.vsync = true;
        assert!((menu_limit_ms(&args, &s, Some(60.0)) - 1000.0 / 60.0).abs() < 1e-9);
        assert!((menu_limit_ms(&args, &s, Some(74.97)) - 1000.0 / 74.97).abs() < 1e-9);
        assert!((menu_limit_ms(&args, &s, Some(144.0)) - cap).abs() < 1e-9);
        assert!((menu_limit_ms(&args, &s, None) - 1000.0 / 60.0).abs() < 1e-9);
        s.vsync = false;
        assert!((menu_limit_ms(&args, &s, Some(60.0)) - cap).abs() < 1e-9);
        s.fps_limit = true;
        s.fps_limit_value = 30;
        assert!((menu_limit_ms(&args, &s, Some(144.0)) - 1000.0 / 30.0).abs() < 1e-9);
        s.fps_limit_value = 144;
        assert!((menu_limit_ms(&args, &s, Some(144.0)) - cap).abs() < 1e-9);
    }

    #[test]
    fn vsync_caps_the_race_at_the_current_monitor_even_if_the_driver_runs_ahead() {
        let mut args = crate::cli::parse(std::iter::empty()).unwrap();
        let mut s = omc_rules::settings::Settings::default();
        s.vsync = true;
        s.fps_limit = false;
        // Simulate an unblocked, extremely fast redraw loop on common monitor refresh rates.
        for hz in [59.94, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
            let interval = display_limit_ms(&args, &s, Some(hz));
            assert!((interval - 1000.0 / hz).abs() < 1e-9);
            let mut limiter = omc_rules::frame_limit::FrameLimiter::default();
            let count = (0..100_000).filter(|i| limiter.take(*i as f64 / 10.0, interval)).count();
            assert!((count as f64 / 10.0 - hz).abs() <= 0.2, "{hz}: {count}");
        }
        for hz in [None, Some(f64::NAN), Some(0.0)] {
            assert_eq!(display_limit_ms(&args, &s, hz), 1000.0 / 60.0);
        }
        // The existing explicit limiter wins if lower; it may not exceed the display with V-sync on.
        s.fps_limit = true;
        s.fps_limit_value = 30;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 1000.0 / 30.0);
        s.fps_limit_value = 144;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 1000.0 / 60.0);
        s.vsync = false;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 1000.0 / 144.0);
        s.fps_limit = false;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 0.0);
        // Command-line overrides and hidden runs keep working.
        args.vsync = Some(true);
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 1000.0 / 60.0);
        args.hidden = true;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 0.0);
        args.hidden = false;
        args.vsync = Some(false);
        s.vsync = true;
        assert_eq!(display_limit_ms(&args, &s, Some(60.0)), 0.0);
    }

    #[test]
    fn vsync_follows_the_command_line_then_the_bench_then_the_options() {
        assert!(!wanted_vsync(None, false, false));
        assert!(wanted_vsync(None, false, true));
        assert!(!wanted_vsync(None, true, true));
        assert!(wanted_vsync(Some(true), true, false));
        assert!(!wanted_vsync(Some(false), false, true));
    }

    // game/input/keyboard.js with bindings.js `DEFAULT_BINDINGS`: arrows and WASD drive, Q and Z shift.
    #[test]
    fn winit_keys_reach_the_default_driving_bindings() {
        assert_eq!(key_code_name(KeyCode::KeyW), "KeyW");
        assert_eq!(key_code_name(KeyCode::ArrowUp), "ArrowUp");
        assert_eq!(key_code_name(KeyCode::PageDown), "PageDown");
        let mut k = KeyboardInput::new(None);
        for code in [KeyCode::ArrowUp, KeyCode::ArrowLeft] {
            k.key_down(&key_code_name(code), false, false);
        }
        let held = k.sample();
        assert!(held.accelerate && held.left && !held.brake && !held.right);
        k.key_up(&key_code_name(KeyCode::ArrowUp));
        k.key_down(&key_code_name(KeyCode::KeyS), false, false);
        k.key_down(&key_code_name(KeyCode::KeyD), false, false);
        k.key_down(&key_code_name(KeyCode::KeyQ), false, false);
        let held = k.sample();
        assert!(!held.accelerate && held.brake && held.right && held.shift_up);
    }
}
