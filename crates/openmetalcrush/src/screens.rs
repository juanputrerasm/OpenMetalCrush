//! The game shell's flow: the menus, the loading board, the race, the results and back, as OpenMTM2's router runs
//! them (`src/app/main.js`, `src/app/router.js`, `src/app/flow.js`; the race screen's loading and leaving in
//! `src/ui/screens/race.js`). The window and the renderer are made once and kept across every screen and race; the
//! menus are the bitmap UI (`omc_ui::bitmap`) drawn through the renderer's 2D layer, the egui panels (Options, the POD
//! manager) over them (`panels`). A race is built on a worker thread while the loading board is up, then run by
//! `app::App` in the same window; its results come back to the Winner's Circle.
//!
//! `--track`, `--pod` and `--fixture` still start a race at once without the menus (`main.rs`); `--menu <screen>`
//! opens the menus on that screen (with `--shot`, a hidden run that saves its picture).
//!
//! The sound (the mixer handed to each race and back, the menu music, the buttons' sounds) and the start videos before
//! the first screen are `menu_sound`'s.

use crate::app::{open_window, App, MenuFlow, Race};
use crate::cli::Args;
use crate::load::LoadTimes;
use crate::menu_race::{self, Built};
use crate::pads::Pads;
use crate::track_scene::Look;
use crate::user_data::UserData;
use omc_assets::install::{find_case_insensitive, mount_file, mount_install};
use omc_assets::pod_set::PodSet;
use omc_assets::ui_art;
use omc_render::{CameraInput, FrameInput, Hud, Layer2d, Light, Renderer, Sprite, SpriteImage};
use omc_rules::catalog::Catalog;
use omc_rules::loading_bar::{race_and_skill, race_info_lines, RaceInfo, LOAD_MESSAGES, LOAD_STEPS};
use omc_rules::menu_data::race_type_name;
use omc_rules::winners::ResultRow;
use omc_ui::bitmap::context::{Art, GameData, GhostRaceParams, MenuAction, MenuContext, PreviewRequest, RaceConfig, RaceRequest, RaceResults};
use omc_ui::bitmap::draw::{DrawList, Image};
use omc_ui::bitmap::font::{Font, Glyph};
use omc_ui::bitmap::menus::{Menus, Route};
use omc_ui::bitmap::nav::{Dir, NavPress, PadNav};
use omc_ui::bitmap::screens::loading::{self, Board};
use omc_ui::bitmap::screens::results::take_results_with;
use omc_ui::bitmap::ui::{Fonts, Input, Key, Skin, StageMap, Ui, UiState};
use omc_ui::panels::{PanelAction, Screen as PanelScreen};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

/// Image ids for the menus' art and fonts. The 2D layer caches textures by id alone, so ids must never be reused
/// when the archives are mounted again after the POD manager closes.
static NEXT_ART_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1000);

fn next_art_id() -> u64 {
    NEXT_ART_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// The menus' art, read from the mounted archives once and kept (the `images` cache of OpenMTM2's `ui/frame.js`).
struct ArtCache {
    vfs: PodSet,
    images: HashMap<String, Option<Image>>,
    texts: HashMap<String, Option<String>>,
}

impl ArtCache {
    fn new(vfs: PodSet) -> ArtCache {
        ArtCache { vfs, images: HashMap::new(), texts: HashMap::new() }
    }

    fn image(&mut self, key: String, load: impl FnOnce(&PodSet) -> Option<omc_assets::image::Image>) -> Option<Image> {
        if let Some(i) = self.images.get(&key) {
            return i.clone();
        }
        let img = load(&self.vfs).map(|i| Image::new(next_art_id(), i.width as u32, i.height as u32, i.rgba));
        self.images.insert(key, img.clone());
        img
    }

    fn text(&mut self, key: String, load: impl FnOnce(&PodSet) -> Option<String>) -> Option<String> {
        if !self.texts.contains_key(&key) {
            let t = load(&self.vfs);
            self.texts.insert(key.clone(), t);
        }
        self.texts[&key].clone()
    }
}

impl Art for ArtCache {
    fn ui_image(&mut self, name: &str) -> Option<Image> {
        self.image(format!("ui:{}", name.to_uppercase()), |v| {
            let image = ui_art::ui_image(v, name);
            // Prefer custom POD strips, with built-in art for the extra window controls.
            let bundled: &[u8] = match name {
                "MAXBTN" => include_bytes!("../../../assets/ui/MAXBTN.png"),
                "RESTBTN" => include_bytes!("../../../assets/ui/RESTBTN.png"),
                "OPTNBTN" => include_bytes!("../../../assets/ui/OPTNBTN.png"),
                _ => return image,
            };
            image.filter(|i| if name == "OPTNBTN" { i.width >= 80 && i.height >= 76 } else { i.width == 20 && i.height >= 80 })
                .or_else(|| omc_assets::image::decode_png_rgba(bundled).ok())
        })
    }
    fn track_picture(&mut self, stem: &str) -> Option<Image> {
        self.image(format!("track:{}", stem.to_uppercase()), |v| ui_art::track_picture(v, stem))
    }
    fn evo_track_picture(&mut self, game: &str, stem: &str) -> Option<Image> {
        self.image(format!("evo:{}:{}", game.to_uppercase(), stem.to_uppercase()), |v| ui_art::evo_track_picture(v, game, stem))
    }
    fn ui_text(&mut self, name: &str) -> Option<String> {
        self.text(format!("ui:{name}"), |v| ui_art::ui_text(v, name))
    }
    fn text_file(&mut self, path: &str) -> Option<String> {
        self.text(path.to_string(), |v| ui_art::text_file(v, path))
    }
}

fn load_fonts(vfs: &PodSet) -> Fonts {
    let font = |stem: &str| {
        ui_art::bitmap_font(vfs, stem).map(|f| Font::new(next_art_id(), f.width, f.height, f.line_height, f.glyphs.iter().map(|(c, g)| (*c, Glyph { x: g.x, y: g.y, w: g.w, h: g.h })), &f.mask))
    };
    // The menus' text in the system's fonts, as OpenMTM2's page writes it (omc_ui::bitmap::ttf); the game's for the board.
    Fonts { body: font("FNT1_480"), small: font("FNTO_480"), title: font("FNT2_480"), system: omc_ui::bitmap::ttf::SystemFonts::shared() }
}

/// The game folder `mount` reads (`game_folder`): `--install`, Options' folder, the executable's, or the development one.
fn install_folder(settings: &omc_rules::settings::Settings) -> PathBuf {
    crate::game_folder::game_folder(&settings.mounts)
}

/// The archives for the menus: the game folder and the add-ons, order and unmounted archives Options keeps
/// (`addons::mount_all`, as the POD manager lists them); with `--pod`, those archives first, then the install's in
/// POD.INI order, as `load.rs` mounts them.
fn mount(args: &Args, settings: &omc_rules::settings::Settings) -> Result<PodSet, String> {
    if args.pods.is_empty() {
        let mounts = crate::game_folder::effective_mounts(&settings.mounts);
        let m = omc_assets::addons::mount_all(&mounts);
        for w in &m.warnings {
            eprintln!("{w}");
        }
        if m.pods.mounts().next().is_none() {
            return Err(format!("{}: no archives mounted (no POD.INI listing them)", install_folder(settings).display()));
        }
        return Ok(m.pods);
    }
    let folder = install_folder(settings);
    let install = mount_install(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut mounts = Vec::new();
    for pod in &args.pods {
        let path = Path::new(pod);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        mounts.push(mount_file(path, &name).map_err(|e| format!("{pod}: {e}"))?);
    }
    for key in &install.ini.keys {
        if let Some(path) = find_case_insensitive(&install.folder, key) {
            if let Ok(m) = mount_file(&path, key) {
                mounts.push(m);
            }
        }
    }
    Ok(PodSet::new(mounts))
}

/// A screen by its name in OpenMTM2's router (`--menu`); `manual:<topic>` opens the Monster Manual on a topic.
fn route_named(name: &str) -> Option<Route> {
    if let Some(topic) = name.strip_prefix("manual:") {
        return Some(Route::Manual { topic: Some(topic.to_string()) });
    }
    Some(match name {
        "start" => Route::Start,
        "drivers" => Route::Drivers,
        "race-select" | "races" => Route::Races,
        "garage" => Route::Garage,
        "hall" => Route::Hall { track: None, selected: None },
        "about" => Route::About,
        "manual" => Route::Manual { topic: None },
        "tournament" => Route::Tournament,
        "drag-event" => Route::DragEvent,
        "net-connect" | "multiplayer" => Route::NetConnect,
        "rooms" => Route::Rooms { invite: None },
        _ => return None,
    })
}

/// The race being built while the loading board is up.
struct Loading {
    request: RaceRequest,
    rx: Receiver<Result<(Race, LoadTimes, Built), String>>,
    board: Board,
    art: Option<Image>,
    began: Instant,
    /// The race built, its GPU side loading behind the board (`App::begin_load`), and how it was built.
    race: Option<(Box<App>, Built)>,
    /// A network race waiting for every machine to have loaded (race.js `await net.link.sync()`).
    syncing: bool,
}

/// The race running.
struct Racing {
    app: Box<App>,
    request: RaceRequest,
    built: Built,
}

enum Phase {
    Menus,
    Loading(Box<Loading>),
    Racing(Box<Racing>),
}

/// Automatic full screen (Options, Display): entering a race from a windowed menu puts the window full screen, and the
/// first menu frame after the race returns it to a window. A race started while the menus were already full screen
/// leaves it alone.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct AutoFullscreen {
    /// The window was put full screen by a race start that still owns it.
    entered: bool,
}

impl AutoFullscreen {
    /// A race starts: true when the caller should put the window full screen. A restart while the session owns the
    /// full screen keeps it; an already full screen menu window stays as the player left it.
    fn race_started(&mut self, enabled: bool, already_fullscreen: bool, can_enter: bool) -> bool {
        if self.entered || !enabled || already_fullscreen || !can_enter {
            return false;
        }
        self.entered = true;
        true
    }

    /// Back at the menus: true when the caller should return the window to a windowed size. Ends the session.
    fn left_race(&mut self, still_fullscreen: bool) -> bool {
        let entered = std::mem::take(&mut self.entered);
        entered && still_fullscreen
    }
}

pub struct Game {
    args: Args,
    launched: Instant,
    /// Options' frame rate limit in the menus (app.rs `FramePacer`).
    pacer: crate::app::FramePacer,
    /// Whether the menus are idle, and the last picture they drew (`MenuIdle`).
    idle: MenuIdle,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// The settings and the egui panels; the race holds them while it runs.
    panels: Option<crate::panels::Shell>,
    pads: Pads,
    pad_nav: PadNav,
    vfs: Option<PodSet>,
    catalog: Catalog,
    art: Option<ArtCache>,
    fonts: Fonts,
    data: Option<GameData>,
    user: UserData,
    /// Whether `hall.json` loaded cleanly. A damaged Hall file must not let a later save prune saved replays.
    hall_prunable: bool,
    race_config: Option<RaceConfig>,
    results: Option<RaceResults>,
    menus: Option<Menus>,
    ui_state: UiState,
    phase: Phase,
    /// Automatic full screen for the race in progress (Options, Display).
    auto_fullscreen: AutoFullscreen,
    input: Input,
    modifiers: ModifiersState,
    /// The keys physically held while the menus or loading board own the window: carried into the race's input
    /// when it starts, so a throttle held through the transition is not lost.
    held_keys: HashSet<String>,
    cursor: Option<[f32; 2]>,
    /// The window's mouse, window pixels: the menus' pointer but in the headset (where the lasers are, `vr_pane`).
    window_cursor: Option<[f32; 2]>,
    /// The truck previews (`menu_preview`).
    preview: crate::menu_preview::MenuPreview,
    rng: u64,
    frames: u64,
    /// The message table the screen on show was made with (`Shell::strings_generation`).
    strings_seen: u64,
    first: Route,
    last_frame: Option<Instant>,
    alerts: Vec<String>,
    /// The race side's hand-overs (`RaceSide`): a loaded race's state, the overlap, the last race's replay.
    side: RaceSide,
    /// The mixer, the menu music, the buttons' sounds and the start videos (`menu_sound`); made when the menus open.
    menu_sound: Option<crate::menu_sound::MenuSound>,
    /// The sounds the screens and the controls named this frame, and the screen's loop.
    frame_sounds: Vec<(&'static str, f32)>,
    frame_loop: Option<&'static str>,
    /// The second preview the screen asked for this frame.
    frame_preview_second: Option<PreviewRequest>,
    /// A file the player picked, for the screen that asked (`MenuAction::OpenFile`).
    picked_file: Option<omc_ui::bitmap::context::PickedFile>,
    /// The network game (`context.net`, `context.netRooms`; `net`), shared with a network race.
    net: std::rc::Rc<std::cell::RefCell<crate::net::Net>>,
    /// What the multiplayer screens read this frame, and the screen whose Status location was told.
    net_view: omc_ui::bitmap::net::NetView,
    net_route: Option<Route>,
    /// The hidden harness's network game (`net_test`).
    net_test: Option<crate::net_test::NetTest>,
    /// The hidden harness is done: the app quits.
    quit: bool,
    pub exit_code: i32,
    /// Headset mode (VR) state across menus, loading, racing, and results.
    vr: crate::vr::VrSession,
    /// Whether an OpenXR runtime and HMD (or `--vr-mock`) are available.
    vr_available: bool,
    vr_mouse_held: bool,
    /// The controllers' lasers on the menus' pane in the headset (`vr_pane`).
    pane_lasers: crate::vr_pane::PaneLasers,
}

/// The idle menus' rate, frames a second (OMC only, user 2026-12-07: a laptop ran hot on a still menu redrawn at
/// `MENU_FPS_MAX`). The menus are still run at it, so a change the player did not cause (a tooltip, the next song's
/// title) shows within a frame of it, and the full rate comes back at once.
const MENU_IDLE_FPS: f64 = 15.0;
/// How long the menus stay at the full rate after the player last did something or the picture last changed, s.
const MENU_ACTIVE_S: f64 = 1.0;

/// The menus' idle state (OMC only; OpenMTM2 redraws the page every animation frame): a frame that would look as the
/// last one drawn is not drawn, the window keeps showing that one, and with nothing changing for `MENU_ACTIVE_S` the
/// menus run at `MENU_IDLE_FPS` in place of the frame rate limit.
#[derive(Default)]
struct MenuIdle {
    /// The last picture the menus drew; None when something else drew the window since (a race, a start video).
    shown: Option<MenuPicture>,
    /// When the player last did something, or the picture last changed.
    active: Option<Instant>,
    /// The next frame is drawn whatever it shows (the window resized or shown again).
    force: bool,
}

impl MenuIdle {
    fn idle(&self, now: Instant) -> bool {
        self.active.is_none_or(|t| now.duration_since(t).as_secs_f64() > MENU_ACTIVE_S)
    }

    /// The player did something: the full rate again, the next frame at once.
    fn wake(&mut self, pacer: &mut crate::app::FramePacer) {
        let now = Instant::now();
        if self.idle(now) {
            pacer.reset();
        }
        self.active = Some(now);
    }
}

/// What a menus frame shows: the bitmap menus' quads and their images, where the world view goes, and the window's size.
/// The panels' (egui) part is compared by the renderer (`Renderer::ui_changed`).
#[derive(PartialEq)]
struct MenuPicture {
    under: Vec<omc_ui::bitmap::draw::Quad>,
    over: Vec<omc_ui::bitmap::draw::Quad>,
    /// Each image's id and pixels (an image redrawn under the same id is a new picture).
    images: Vec<(u64, usize)>,
    world: Option<[f32; 4]>,
    clear: [u8; 3],
    size: (u32, u32),
}

impl MenuPicture {
    fn of(out: DrawList, size: (u32, u32)) -> MenuPicture {
        let images = out.images.iter().map(|i| (i.id, Arc::as_ptr(&i.rgba) as usize)).collect();
        MenuPicture { under: out.under, over: out.over, images, world: out.world_viewport, clear: out.clear, size }
    }
}

fn xorshift(s: &mut u64) -> f64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    (*s >> 11) as f64 / (1u64 << 53) as f64
}

/// The first screen (`main.js`): an invite link goes to its room, `--menu` picks one, then Options' "Skip start screen"
/// opens Driver Check-in instead of the Start screen.
fn opening_route(invite: Option<(String, String)>, menu: Option<&str>, skip_start_screen: bool) -> Route {
    if let Some(i) = invite {
        return Route::Rooms { invite: Some(i) };
    }
    if let Some(route) = menu.and_then(route_named) {
        return route;
    }
    if skip_start_screen {
        Route::Drivers
    } else {
        Route::Start
    }
}

impl Game {
    pub fn new(args: Args, launched: Instant) -> Game {
        // An invite link (`?room=CODE&server=address`, app/net.js `inviteLink`) goes straight to that room (main.js).
        let invite = args.invite.as_deref().and_then(crate::cli::invite_of);
        let panels = crate::panels::Shell::load();
        let first = opening_route(invite, args.menu.as_deref(), panels.settings.skip_start_screen);
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
        let vr_available = args.vr_mock || omc_render::xr::probe_xr().is_available();
        Game {
            args,
            launched,
            pacer: crate::app::FramePacer::default(),
            idle: MenuIdle::default(),
            window: None,
            renderer: None,
            panels: Some(panels),
            pads: Pads::new(),
            pad_nav: PadNav::default(),
            vfs: None,
            catalog: Catalog::default(),
            art: None,
            fonts: Fonts::default(),
            data: None,
            user: UserData::new(&crate::storage::config_dir()),
            hall_prunable: true,
            race_config: None,
            results: None,
            menus: None,
            ui_state: UiState::default(),
            phase: Phase::Menus,
            auto_fullscreen: AutoFullscreen::default(),
            input: Input::default(),
            modifiers: ModifiersState::default(),
            held_keys: HashSet::new(),
            cursor: None,
            window_cursor: None,
            preview: Default::default(),
            rng: seed,
            frames: 0,
            strings_seen: 0,
            first,
            last_frame: None,
            alerts: Vec::new(),
            side: RaceSide::default(),
            menu_sound: None,
            frame_sounds: Vec::new(),
            frame_loop: None,
            frame_preview_second: None,
            picked_file: None,
            net: Default::default(),
            net_view: Default::default(),
            net_route: None,
            net_test: crate::net_test::NetTest::from_env(),
            quit: false,
            exit_code: 0,
            vr: crate::vr::VrSession::default(),
            vr_available,
            vr_mouse_held: false,
            pane_lasers: crate::vr_pane::PaneLasers::default(),
        }
    }

    /// The archives, the catalogue, the fonts and the stock tournaments, read afresh (at start, after the POD manager).
    fn remount(&mut self) -> Result<(), String> {
        let panels = self.panels.as_ref().expect("the panels");
        let vfs = mount(&self.args, &panels.settings)?;
        self.catalog = omc_assets::catalog::build_catalog(&vfs);
        self.catalog.keep_mtm1_apart(panels.settings.mtm1_trucks_apart);
        for p in self.catalog.problems.iter().take(8) {
            eprintln!("{p}");
        }
        self.fonts = load_fonts(&vfs);
        // What the menus and Options go by: what the archives just mounted hold (OpenMTM2's `context.features`).
        let info = crate::panels::InstallInfo::of_install(Some(&install_folder(&panels.settings)), &vfs);
        if let Some(ui) = self.panels.as_mut().and_then(|p| p.ui.as_mut()) {
            ui.info = info;
        }
        let stock = ui_art::tournaments(&vfs)
            .into_iter()
            .map(|(path, trn, description)| {
                let mut t = omc_rules::tournament::tournament_from_trn(&trn, &self.catalog.tracks, Some(path), true);
                t.description = description;
                t
            })
            .collect();
        let hall_replays = self.user.hall_replay_infos();
        if let Some(d) = self.data.as_mut() {
            d.stock_tournaments = stock;
            d.own_tournaments = self.user.tournaments(&self.catalog);
            d.hall_replays = hall_replays;
        } else {
            let (hall, hall_ok) = self.user.hall_state();
            self.hall_prunable = hall_ok;
            self.data = Some(GameData {
                settings: Default::default(),
                profiles: self.user.profiles(),
                hall,
                hall_replays,
                own_tournaments: self.user.tournaments(&self.catalog),
                stock_tournaments: stock,
                tournament: self.user.tournament_run(),
                drag_weekend: None,
                dirty: Default::default(),
            });
            // A dev switch for the hidden menu pictures (`OMC_SHOT_TRUCK=<file>` with `--menu ... --shot`): the driver's
            // truck for this run only, never saved (the profiles are not marked changed).
            if let (Some(t), Some(d)) = (std::env::var("OMC_SHOT_TRUCK").ok(), self.data.as_mut()) {
                d.profiles.current_driver_mut().last_truck = Some(t);
            }
        }
        self.art = Some(ArtCache::new(vfs.clone()));
        self.net.borrow_mut().set_archives(Some(vfs.clone()), &self.catalog);
        if let Some(m) = self.menu_sound.as_mut() {
            m.reload(&vfs, &self.catalog);
        }
        self.vfs = Some(vfs);
        self.preview.forget();
        if let Some(r) = self.renderer.as_mut() {
            r.unload_track();
        }
        Ok(())
    }

    /// The window, the archives and the player's data, then the first screen.
    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let panels = self.panels.as_mut().expect("the panels");
        let filtered = panels.settings.look.as_str() != "classic";
        let xr = if self.args.vr_mock {
            omc_render::xr::XrMode::Mock
        } else if self.args.vr {
            omc_render::xr::XrMode::OpenXr
        } else {
            omc_render::xr::XrMode::Off
        };
        let scale = panels.settings.vr.render_scale;
        let (window, renderer) = open_window(&self.args, event_loop, filtered, panels.settings.pipeline_cache, None, xr, scale)?;
        panels.attach(&window, &renderer);
        if let Some(ui) = panels.ui.as_mut() {
            ui.vr_available = self.vr_available;
        }
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.remount()?;
        // The sound, and the start videos before the first screen (main.js); the menu music once they are over.
        if let (Some(vfs), Some(panels)) = (self.vfs.as_ref(), self.panels.as_ref()) {
            let quiet = self.args.hidden() || self.args.bench.is_some();
            let install = crate::menu_sound::install_folder(&panels.settings);
            let mut sound = crate::menu_sound::MenuSound::new(vfs, &self.catalog, &panels.settings, quiet, install);
            if !sound.start_intro(&panels.settings) {
                sound.start_music();
            }
            self.menu_sound = Some(sound);
        }
        let first = self.first.clone();
        // No graphics card to draw with (Windows's WARP, a software Vulkan): said once at the start, so a player knows
        // why the game crawls before reporting it (OMC only, user 2026-12-01).
        let software = self.renderer.as_ref().filter(|r| r.software()).map(|r| crate::app::software_warning(r.adapter_name()));
        let quiet = self.args.hidden() || self.args.bench.is_some();
        self.run_menus(|menus, _ui, ctx| {
            let mut m = Menus::new(first, ctx);
            if let (Some(text), false) = (software, quiet) {
                m.alert(text);
            }
            *menus = Some(m);
        });
        self.strings_seen = self.panels.as_ref().map_or(0, |p| p.strings_generation());
        Ok(())
    }

    /// Runs `f` with the menus and a context over the game's state, then stores what changed; the actions and the
    /// preview the screens asked for come back.
    fn run_menus<R>(&mut self, f: impl FnOnce(&mut Option<Menus>, &mut UiState, &mut MenuContext) -> R) -> (R, Vec<MenuAction>, Option<PreviewRequest>) {
        let panels = self.panels.as_mut().expect("the panels");
        // "Keep MTM1 trucks apart" read each time the menus run, as OpenMTM2 reads it on every `catalog` call.
        self.catalog.keep_mtm1_apart(panels.settings.mtm1_trucks_apart);
        let data = self.data.as_mut().expect("the player's data");
        data.settings = std::mem::take(&mut panels.settings);
        let features = panels.ui.as_ref().map(|u| u.info.features).unwrap_or_default();
        let today = crate::storage::iso_now()[..10].to_string();
        let mut rng = self.rng;
        let mut random = move || xorshift(&mut rng);
        let art = self.art.as_mut().expect("the art");
        let strings = panels.strings();
        let vfs = self.vfs.as_ref();
        let field_size = |settings: &omc_rules::settings::Settings, truck: Option<&str>, track: Option<&omc_rules::catalog::CatalogTrack>| vfs.map_or(8, |v| menu_race::field_size(v, settings, truck, track));
        let mut ctx = MenuContext {
            art,
            catalog: &self.catalog,
            data,
            race_config: &mut self.race_config,
            results: self.results.as_ref(),
            product: (crate::product::NAME, crate::product::VERSION),
            build: crate::product::BUILD,
            fullscreen: self.window.as_ref().is_some_and(|w| w.fullscreen().is_some()),
            features,
            field_size: &field_size,
            preview: None,
            preview_second: None,
            actions: Vec::new(),
            sounds: Vec::new(),
            looped: None,
            file: self.picked_file.take(),
            now_ms: self.launched.elapsed().as_secs_f64() * 1e3,
            today,
            random: &mut random,
            net: &self.net_view,
            strings: &strings,
            vr_available: self.vr_available,
            vr_active: self.renderer.as_ref().is_some_and(|r| r.xr_active()),
        };
        let out = f(&mut self.menus, &mut self.ui_state, &mut ctx);
        let actions = std::mem::take(&mut ctx.actions);
        let preview = ctx.preview.take();
        self.frame_preview_second = ctx.preview_second.take();
        self.frame_sounds.append(&mut ctx.sounds);
        self.frame_loop = self.frame_loop.or(ctx.looped);
        drop(ctx);
        self.frame_sounds.append(&mut self.ui_state.sounds);
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let data = self.data.as_mut().expect("the player's data");
        self.panels.as_mut().expect("the panels").settings = std::mem::take(&mut data.settings);
        self.save_data();
        (out, actions, preview)
    }

    /// What the screens changed, written to the config folder.
    fn save_data(&mut self) {
        let (Some(data), Some(panels)) = (self.data.as_mut(), self.panels.as_ref()) else { return };
        let d = std::mem::take(&mut data.dirty);
        let report = |r: Result<(), String>| {
            if let Err(e) = r {
                eprintln!("{}: {e}", crate::product::NAME);
            }
        };
        if d.settings {
            report(panels.storage.save_settings(&panels.settings).map_err(|e| e.to_string()));
        }
        if d.profiles {
            report(self.user.write("profiles", &serde_json::to_value(&data.profiles).unwrap_or_default()));
        }
        if d.hall {
            let saved = self.user.write("hall", &serde_json::to_value(&data.hall).unwrap_or_default());
            if saved.is_ok() {
                // Only remove replay files that the committed Hall no longer references; a failed write or a damaged
                // Hall load leaves unreferenced replays in place as recoverable orphans.
                if self.hall_prunable {
                    self.user.prune_hall_replays(&data.hall);
                }
                data.hall_replays = self.user.hall_replay_infos();
            }
            report(saved);
        }
        if d.tournaments {
            report(self.user.save_tournaments(&data.own_tournaments, data.stock_tournaments.len()));
        }
        if d.run {
            report(self.user.save_tournament_run(data.tournament.as_ref()));
        }
    }

    /// The frame's input, taken; the gamepad's menu presses added.
    /// The menus' frame interval, ms: Options' limit or `MENU_FPS_MAX` (`menu_limit_ms`), `MENU_IDLE_FPS` when idle.
    /// A start video, the loading screen and the hidden harness keep the full rate.
    fn menu_interval_ms(&self, refresh_hz: Option<f64>) -> f64 {
        let limit = self.panels.as_ref().map_or(1000.0 / crate::app::MENU_FPS_MAX, |p| crate::app::menu_limit_ms(&self.args, &p.settings, refresh_hz));
        let busy = !matches!(self.phase, Phase::Menus) || self.args.hidden() || self.menu_sound.as_ref().is_some_and(|m| m.video_playing());
        if busy || !self.idle.idle(Instant::now()) {
            limit
        } else {
            limit.max(1000.0 / MENU_IDLE_FPS)
        }
    }

    fn take_input(&mut self) -> Input {
        if let Some(p) = self.panels.as_ref().filter(|p| p.settings.wheel != self.pads.wheel) {
            self.pads.wheel = p.settings.wheel.clone();
        }
        self.pads.update();
        let now = self.launched.elapsed().as_secs_f64() * 1e3;
        let captured = self.panels.as_ref().and_then(|p| p.ui.as_ref()).is_some_and(|u| u.pad_captured());
        match self.pads.pad().filter(|_| !captured) {
            Some(p) => {
                let presses = self.pad_nav.poll(&p.pressed, [p.axes[0], p.axes[1]], now);
                self.input.keys.extend(presses.into_iter().map(Key::Nav));
            }
            None => self.pad_nav.reset(),
        }
        let mut input = std::mem::take(&mut self.input);
        input.pointer = self.cursor;
        input.now_ms = now;
        input.down = self.input.down || input.down;
        self.input.down = input.down;
        input
    }

    /// One frame of the menus, or of the loading board. In the headset both hang on a pane (`vr_pane`).
    fn menus_frame(&mut self, event_loop: &ActiveEventLoop) {
        // Automatic full screen: the first frame that actually shows the menus after a race returns to a window. A
        // race restarting straight into the loading board, or the next demo, stays full screen.
        if matches!(self.phase, Phase::Menus) {
            let still_fullscreen = self.window.as_ref().is_some_and(|w| w.fullscreen().is_some());
            if self.auto_fullscreen.left_race(still_fullscreen) {
                if let Some(w) = &self.window {
                    w.set_fullscreen(None);
                }
            }
        }
        let now = Instant::now();
        let dt = self.last_frame.map(|t| (now - t).as_secs_f64()).unwrap_or(0.0).min(0.1);
        self.last_frame = Some(now);
        self.frames += 1;
        let headset = self.renderer.as_ref().is_some_and(|r| r.xr_active());
        // In the headset: the frame's poses, and the lasers on the pane taken as the mouse.
        let xf = match headset {
            true => match self.vr_pane_input() {
                Some(xf) => Some(xf),
                None => return,
            },
            false => None,
        };
        // The start videos, over everything, before the menus (ui/video-player.js). The headset's pane shows none.
        if self.menu_sound.as_ref().is_some_and(|m| m.video_playing()) {
            self.pads.update();
            let pad_down = self.pads.pad().is_some_and(|p| p.pressed.iter().any(|b| *b));
            let (Some(m), Some(r)) = (self.menu_sound.as_mut(), self.renderer.as_mut()) else { return };
            if headset {
                m.stop_videos(r);
            } else if m.video_frame(r, pad_down) {
                self.idle.shown = None;
                return;
            }
            m.start_music();
            self.input = Input::default();
        }
        let input = self.take_input();
        self.net_frame();
        if self.quit {
            event_loop.exit();
            return;
        }
        let Some((w, h)) = self.renderer.as_ref().map(|r| r.size()) else { return };
        // The dialogs' page pixels at the display's scale (ui::FontKind::DialogTitle).
        let css_px = self.window.as_ref().map(|w| w.scale_factor() as f32).unwrap_or(1.0);
        let map = StageMap::fit(w as f32, h as f32).with_css_px(css_px);
        let mut out = DrawList::default();
        let mut fonts = self.fonts.clone();
        // The loading board in OpenMTM2's own font with "OpenMTM2 font in-game", or when the archives lack FNT1_480
        // (bitmap-text.js `loadFont`, as the race's HUD: `HudArt::with_system_font`).
        if matches!(self.phase, Phase::Loading(_)) {
            let system = self.panels.as_ref().is_some_and(|p| p.settings.system_font);
            if system || fonts.body.is_none() {
                let line = fonts.body.as_ref().map_or_else(|| omc_ui::bitmap::font::stock_line_height("FNT1_480"), |f| f.line_height);
                fonts.body = Some(omc_ui::bitmap::font::Font::system(line));
            }
        }
        let mut actions = Vec::new();
        let mut preview = None;
        let blocked = self.panels.as_ref().is_some_and(|p| p.blocks_game_input());
        let input = if blocked { Input { now_ms: input.now_ms, ..Default::default() } } else { input };
        if let Phase::Loading(l) = &self.phase {
            let mut state = UiState::default();
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, map, Skin::Classic);
            loading::draw(&mut ui, l.art.as_ref(), &l.board);
            ui.finish();
        } else {
            let skin = {
                let panels = self.panels.as_ref();
                let features = panels.and_then(|p| p.ui.as_ref()).map(|u| u.info.features).unwrap_or_default();
                if features.classic_menus(panels.map(|p| p.settings.skin).unwrap_or_default()) {
                    Skin::Classic
                } else {
                    Skin::Modern
                }
            };
            let alerts = std::mem::take(&mut self.alerts);
            // A new language or wording (Options, Setup, the console): the screen under the dialog is made again with
            // it, as options-panel.js `redraw` does.
            let generation = self.panels.as_ref().map_or(0, |p| p.strings_generation());
            let redraw = std::mem::replace(&mut self.strings_seen, generation) != generation;
            let ((), a, p) = self.run_menus(|menus, state, ctx| {
                if let (Some(m), true) = (menus.as_mut(), redraw) {
                    m.refresh(ctx);
                }
                ctx.actions.extend(alerts.into_iter().map(MenuAction::Alert));
                let mut ui = Ui::new(&input, state, &mut out, &fonts, map, skin);
                if let Some(m) = menus.as_mut() {
                    m.frame(&mut ui, ctx);
                }
                ui.finish();
            });
            actions = a;
            preview = p;
        }
        // The menus' sound for this frame: the buttons' sounds, the screen's loop, the music to match the options.
        let sounds = std::mem::take(&mut self.frame_sounds);
        let looped = self.frame_loop.take().filter(|_| matches!(self.phase, Phase::Menus));
        if let (Some(m), Some(p)) = (self.menu_sound.as_mut(), self.panels.as_mut()) {
            m.frame(&p.settings, &sounds, looped);
            if let Some(ui) = p.ui.as_mut().filter(|u| u.jukebox.is_open()) {
                ui.jukebox.view = m.jukebox_view();
            }
        }
        // The panels' egui pass, over the menus, with the version mark in the corner (ui/watermark.js `mountWatermark`:
        // FNT1_480, or OpenMTM2's own font with "OpenMTM2 font in-game").
        let window = self.window.clone().expect("the window");
        let mut mark = Hud::default();
        {
            let size = window.inner_size();
            let system = self.panels.as_ref().is_some_and(|p| p.settings.system_font);
            // A missing FNT1_480 (the free pack) writes it in OpenMTM2's own font too, at the retail line (v0.8.0).
            let font = Some(match self.fonts.body.as_ref() {
                Some(f) if !system => f.clone(),
                f => omc_ui::bitmap::font::Font::system(f.map_or_else(|| omc_ui::bitmap::font::stock_line_height("FNT1_480"), |f| f.line_height)),
            });
            crate::hud_draw::watermark(&mut mark, [size.width as f64, size.height as f64], window.scale_factor(), font.as_ref(), 0.0);
        }
        let panel_actions = {
            let (Some(panels), Some(renderer)) = (self.panels.as_mut(), self.renderer.as_mut()) else { return };
            panels.frame(&window, renderer, &mut self.pads, &mark)
        };
        let pf = self.preview_frame(preview.as_ref(), dt, map, &mut out, headset);
        let layer = to_layer(&out);
        if let Some(xf) = xf {
            self.vr_pane_draw(&xf, &layer, &mark, &pf);
        } else {
            self.menus_draw(out, layer, &mark, &pf, (w, h), now);
        }
        for a in panel_actions {
            self.panel_action(a, event_loop);
        }
        for a in actions {
            self.menu_action(a, event_loop);
        }
        self.poll_loading();
        // `--panel <name>`: a panel opened over the screen once it is up (a dev check).
        if self.frames == 10 && matches!(self.phase, Phase::Menus) {
            if let (Some(name), Some(panels), Some(window), Some(renderer)) = (self.args.panel.clone(), self.panels.as_mut(), self.window.as_ref(), self.renderer.as_ref()) {
                let adapter = renderer.adapter_name().to_string();
                let settings = panels.settings.clone();
                if let Some(ui) = panels.ui.as_mut() {
                    ui.open_named(window, &mut self.pads, &adapter, &settings, &name);
                }
            }
        }
        // The hidden picture of a screen (`--menu <screen> --shot <file>`).
        if let (Some(path), true, true) = (self.args.shot.clone(), matches!(self.phase, Phase::Menus), self.args.menu.is_some()) {
            if self.frames >= 40 {
                if let Some(r) = self.renderer.as_ref() {
                    r.wait_idle();
                    match r.read_hidden_frame() {
                        Some((w, h, px)) => {
                            if let Err(e) = crate::bench::write_bmp(&path, w, h, &px) {
                                eprintln!("{path}: {e}");
                                self.exit_code = 1;
                            }
                        }
                        None => {
                            eprintln!("--shot: no picture was drawn");
                            self.exit_code = 1;
                        }
                    }
                }
                event_loop.exit();
            }
        }
    }

    /// The menus' picture on the window, unless it looks as the last one drawn.
    fn menus_draw(&mut self, out: DrawList, layer: Layer2d, mark: &Hud, pf: &crate::menu_preview::PreviewFrame, (w, h): (u32, u32), now: Instant) {
        // A frame that looks as the last one drawn is not drawn (`MenuIdle`); a live truck preview, a still to read
        // back, a hidden run and a window that gave no picture last time always are.
        let picture = MenuPicture::of(out, (w, h));
        let (ui_changed, ui_busy) = self.renderer.as_ref().map_or((true, false), |r| r.ui_changed());
        let changed = self.idle.shown.as_ref() != Some(&picture) || ui_changed;
        let live = picture.world.is_some();
        if changed || ui_busy || live || matches!(self.phase, Phase::Loading(_)) {
            self.idle.active = Some(now);
        }
        let hidden_window = self.renderer.as_ref().is_some_and(|r| r.surface_hidden());
        let draw = changed || live || self.idle.force || hidden_window || pf.capture.is_some() || self.args.hidden();
        if draw {
            self.idle.force = false;
            self.idle.shown = Some(picture);
        }
        if let Some(r) = self.renderer.as_mut().filter(|_| draw) {
            // A still preview is drawn once into the hidden picture and read back (`menu_preview`).
            r.draw_offscreen = self.args.hidden() || pf.capture.is_some();
            // Options' V-sync, at once (render/xr/xr-host.js reads it every frame); `--vsync` overrides it.
            r.set_vsync(crate::app::wanted_vsync(self.args.vsync, self.args.bench.is_some(), self.panels.as_ref().is_none_or(|p| p.settings.vsync)));
            r.set_forest_model_ft(self.panels.as_ref().map_or(omc_rules::settings::EVO_FOREST_MODEL_FT, |p| p.settings.evo_forest_model_ft) as f32);
            let input = FrameInput {
                camera: pf.camera,
                trucks: &pf.trucks,
                moved: &pf.moved,
                start_lights_on: false,
                fog: omc_render::fog::weather_fog(0, omc_render::fog::sky_average(&[]), 2000.0),
                draw_distance_ft: 2000.0,
                time_s: self.launched.elapsed().as_secs_f64(),
                light: Light::default(),
                backdrops: false,
                hud: mark,
                layer: Some(&layer),
                race: omc_render::renderer::RaceDraw { flags: &pf.flags, ..Default::default() },
            };
            r.render(&input);
            if let Some((truck, rect)) = &pf.capture {
                r.wait_idle();
                if let Some((w, h, px)) = r.read_hidden_frame() {
                    self.preview.keep_still(truck, *rect, w, h, &px);
                }
            }
        }
    }

    /// The headset's frame begun, and its lasers on the menus' pane taken as the mouse and the menus' keys (OMC's own,
    /// `vr_pane`). None when there is nothing to draw: the session ended (the window's menus again).
    fn vr_pane_input(&mut self) -> Option<omc_render::xr::XrFrameState> {
        let xf = self.renderer.as_mut().and_then(|r| r.xr_begin_frame(self.vr.calibration))?;
        if xf.session_exited {
            self.leave_vr();
            return None;
        }
        // Only from a located head: before the session runs the pose is the default (vr.rs `recenter`).
        if (!self.vr.calibrated || xf.recentered) && xf.tracked {
            self.vr.recenter(xf.head_pos_m, xf.head_quat);
        }
        let (w, h) = self.renderer.as_ref()?.size();
        let p = self.pane_lasers.step(&xf, &crate::vr_pane::pane([w, h], &[]), [w, h]);
        self.cursor = p.pointer;
        // A press on the panels (egui) is theirs, as the window's mouse is (`Panels::on_window_event`).
        let panels_take = self.panels.as_ref().is_some_and(|p| p.wants_pointer());
        if p.pressed && !panels_take {
            self.input.pressed = true;
            self.input.down = true;
        }
        if p.released {
            self.input.down = false;
        }
        self.input.wheel += p.wheel;
        if p.accept {
            self.input.keys.push(Key::Nav(NavPress::Accept));
        }
        if p.back {
            self.input.keys.push(Key::Nav(NavPress::Back));
        }
        if p.recenter {
            self.vr.calibrated = false;
        }
        if p.pressed || p.released || p.pointer.is_some() || p.wheel != 0.0 {
            self.idle.wake(&mut self.pacer);
        }
        if let (Some(panels), Some(window)) = (self.panels.as_mut(), self.window.as_ref()) {
            let button = if p.pressed { Some(true) } else if p.released { Some(false) } else { None };
            panels.laser(window, p.pointer, button, p.wheel);
        }
        self.vr.beams = p.beams;
        self.vr.hit_dot_m = p.dot;
        Some(xf)
    }

    /// The menus in the headset: their picture on the pane, the previews seen through its windows, the lasers.
    fn vr_pane_draw(&mut self, xf: &omc_render::xr::XrFrameState, layer: &Layer2d, mark: &Hud, pf: &crate::menu_preview::PreviewFrame) {
        let time_s = self.launched.elapsed().as_secs_f64();
        let Some(r) = self.renderer.as_mut() else { return };
        r.draw_offscreen = self.args.hidden();
        let (w, h) = r.size();
        let pane = crate::vr_pane::pane([w, h], &pf.windows);
        r.draw_menu_pane(layer, mark);
        let input = FrameInput {
            camera: pf.camera,
            trucks: &pf.trucks,
            moved: &pf.moved,
            start_lights_on: false,
            fog: omc_render::fog::weather_fog(0, omc_render::fog::sky_average(&[]), 2000.0),
            draw_distance_ft: 2000.0,
            time_s,
            light: Light::default(),
            backdrops: false,
            hud: mark,
            layer: None,
            race: omc_render::renderer::RaceDraw { flags: &pf.flags, ..Default::default() },
        };
        let xr_in = omc_render::xr::XrRenderInput {
            seat_pos_scene: [0.0, 5.2, 0.0],
            seat_quat: [0.0, 0.0, 0.0, 1.0],
            calibration: self.vr.calibration,
            eyes: xf.eyes,
            idle_stage: true,
            cab: None,
            boards: &[],
            beams: &self.vr.beams,
            hit_dot_m: self.vr.hit_dot_m,
            pane: Some(&pane),
        };
        r.render_xr(&input, &xr_in);
    }

    /// The truck previews the screen asked for: loaded into the renderer when they changed, this frame's view (each, as
    /// windows in the headset's pane).
    fn preview_frame(&mut self, req: Option<&PreviewRequest>, dt: f64, map: StageMap, out: &mut DrawList, headset: bool) -> crate::menu_preview::PreviewFrame {
        let reqs: Vec<PreviewRequest> = req.into_iter().cloned().chain(self.frame_preview_second.take()).collect();
        let default_settings = omc_rules::settings::Settings::default();
        let settings = self.panels.as_ref().map(|p| &p.settings).unwrap_or(&default_settings);
        let look = if settings.look.as_str() == "classic" { Look::Classic } else { Look::Enhanced };
        let (Some(renderer), Some(vfs)) = (self.renderer.as_mut(), self.vfs.as_ref()) else {
            return crate::menu_preview::PreviewFrame { trucks: Vec::new(), flags: Vec::new(), camera: CameraInput { position: [0.0, 12.0, -40.0], forward: [0.0, -0.1, 1.0], up: [0.0, 1.0, 0.0], fov_deg: 60.0 }, moved: Vec::new(), capture: None, windows: Vec::new() };
        };
        self.preview.frame(renderer, vfs, look, settings, &reqs, (dt, map), out, headset)
    }

    fn menu_action(&mut self, a: MenuAction, event_loop: &ActiveEventLoop) {
        match a {
            MenuAction::StartRace(req) => self.start_loading(req),
            MenuAction::Minimize => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            MenuAction::ToggleFullscreen => {
                if let Some(w) = &self.window {
                    w.set_fullscreen(if w.fullscreen().is_some() { None } else { Some(winit::window::Fullscreen::Borderless(None)) });
                }
            }
            MenuAction::OpenPodManager => {
                let (Some(panels), Some(window), Some(renderer)) = (self.panels.as_mut(), self.window.as_ref(), self.renderer.as_ref()) else {
                    return;
                };
                let adapter = renderer.adapter_name().to_string();
                let settings = panels.settings.clone();
                if let Some(ui) = panels.ui.as_mut() {
                    ui.open_named(window, &mut self.pads, &adapter, &settings, "pod-manager");
                }
            }
            MenuAction::OpenOptions => {
                let (Some(panels), Some(window), Some(renderer)) = (self.panels.as_mut(), self.window.as_ref(), self.renderer.as_ref()) else { return };
                let adapter = renderer.adapter_name().to_string();
                let settings = panels.settings.clone();
                if let Some(ui) = panels.ui.as_mut() {
                    ui.options.has_results = self.results.is_some();
                    ui.open_options(window, &mut self.pads, &adapter, &settings, None, None, false);
                }
            }
            MenuAction::OpenExtensionOptions(id) => {
                let (Some(panels), Some(window), Some(renderer)) = (self.panels.as_mut(), self.window.as_ref(), self.renderer.as_ref()) else { return };
                let adapter = renderer.adapter_name().to_string();
                let settings = panels.settings.clone();
                if let Some(ui) = panels.ui.as_mut() {
                    ui.options.has_results = self.results.is_some();
                    ui.open_options(window, &mut self.pads, &adapter, &settings, Some("Extensions"), Some(&id), false);
                }
            }
            MenuAction::OpenUrl(url) => open_url(&url),
            MenuAction::FlyBy { track, weather } => self.start_fly_by(&track, weather.map(|w| w as i32), None),
            MenuAction::InstantReplay => match self.side.last_replay.clone() {
                Some(r) => self.start_replay(r.replay, r.track, Some(r.names), r.extension, r.surface_boxes, r.truck_scale, r.conditions),
                None => self.alert_tag("There is no replay to show.", &[]),
            },
            MenuAction::HallReplay(id) => match self.user.read_hall_replay_file(&id) {
                Ok((r, conditions)) => self.start_replay(r, None, None, None, None, 1.0, conditions),
                Err(_) => self.alert_tag("There is no replay to show.", &[]),
            },
            MenuAction::HallRace(id) => self.start_hall_race(&id),
            MenuAction::Alert(m) => self.alert(&m),
            MenuAction::OpenFile { purpose, title, extensions } => {
                let title = self.panels.as_ref().map(|p| p.strings().tr(title)).unwrap_or_default();
                let pick = rfd::FileDialog::new().set_title(title).add_filter(extensions.join(", "), extensions).pick_file();
                if let Some(path) = pick {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match std::fs::read(&path) {
                        Ok(bytes) => self.picked_file = Some(omc_ui::bitmap::context::PickedFile { purpose, name, bytes }),
                        Err(e) => self.alert(&format!("{}: {e}", path.display())),
                    }
                }
            }
            MenuAction::SaveFile { title, name, bytes, extensions } => {
                let title = self.panels.as_ref().map(|p| p.strings().tr(title)).unwrap_or_default();
                let pick = rfd::FileDialog::new().set_title(title).set_file_name(&name).add_filter(extensions.join(", "), extensions).save_file();
                if let Some(path) = pick {
                    if let Err(e) = std::fs::write(&path, bytes) {
                        self.alert(&format!("{}: {e}", path.display()));
                    }
                }
            }
            MenuAction::Net(r) => {
                self.net_request(r);
                self.net_outs();
            }
            MenuAction::ToggleVr => {
                if self.renderer.as_ref().is_some_and(|r| r.xr_active()) {
                    self.leave_vr();
                } else {
                    self.enter_vr();
                }
            }
            MenuAction::Quit => event_loop.exit(),
        }
    }

    /// The network game's turn this frame (app/net.js's promises and listeners): what it ended in, then the view the
    /// screens read, and the Status location of the screen shown (frame.js `NET_LOCATIONS`).
    fn net_frame(&mut self) {
        let (Some(panels), Some(data)) = (self.panels.as_ref(), self.data.as_ref()) else { return };
        let strings = panels.strings();
        let t = |tag: &str, args: &[String]| strings.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>());
        let mut rng = self.rng ^ 0x1405_7b7e_f767_814f;
        let mut random = move || xorshift(&mut rng);
        let driver = data.profiles.current_driver().clone();
        {
            let mut env = crate::net::Env { settings: &panels.settings, driver: &driver, catalog: &self.catalog, race_config: self.race_config.as_ref(), t: &t, random: &mut random };
            let mut n = self.net.borrow_mut();
            n.update(&mut env);
            if matches!(self.phase, Phase::Menus) {
                n.missing_frame(&env);
            }
            n.fill_view(&env);
            self.net_view = n.view.clone();
        }
        let route = self.menus.as_ref().map(|m| m.route().clone());
        if route != self.net_route {
            if let Some(l) = route.as_ref().and_then(crate::net::location_of) {
                self.net.borrow_mut().set_location(l);
            }
            self.net_route = route;
        }
        // The room's drag weekend is under way: everybody goes to its screen (net-weekend.js `followWeekend`).
        let follow = self.net_view.game.as_ref().and_then(|g| g.weekend.as_ref()).is_some_and(|w| w.follow);
        if follow && matches!(self.phase, Phase::Menus) && matches!(self.net_route, Some(Route::Multiplayer | Route::Races | Route::Drivers)) {
            self.go_screen(Route::NetWeekend);
        }
        self.net_outs();
        if let Some(mut test) = self.net_test.take() {
            // The host's track, as the Races screen would keep it (`setRaceConfig`).
            if test.is_host() && self.race_config.as_ref().is_none_or(|c| c.track != test.track) {
                if let Some(t) = self.catalog.track(&test.track) {
                    self.race_config = Some(omc_ui::bitmap::context::RaceConfig {
                        mode: t.race_type.clone(),
                        track: t.key().to_string(),
                        laps: t.default_laps.max(1),
                        difficulty: 1,
                        game_mode: if test.mode.is_empty() { "default".into() } else { test.mode.clone() },
                        opponents: Vec::new(),
                        weather: Some(0),
                        free_roam: false,
                        spectator: false,
                        playable: true,
                    });
                }
            }
            let loading = !matches!(self.phase, Phase::Menus);
            for r in test.menus_frame(&self.net_view, self.menus.as_ref().map(|m| m.route()), loading) {
                self.net_request(r);
            }
            if test.done() {
                self.exit_code = test.report(&self.net.borrow());
                self.quit = true;
            }
            self.net_test = Some(test);
            self.net_outs();
        }
    }

    /// A screen's request of the network game.
    fn net_request(&mut self, r: omc_ui::bitmap::net::NetRequest) {
        let (Some(panels), Some(data)) = (self.panels.as_mut(), self.data.as_ref()) else { return };
        let strings = panels.strings();
        let t = |tag: &str, args: &[String]| strings.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>());
        let mut rng = self.rng ^ 0x2f1a_9c3b_77e0_4d21;
        let mut random = move || xorshift(&mut rng);
        let driver = data.profiles.current_driver().clone();
        let snapshot = panels.settings.clone();
        let mut env = crate::net::Env { settings: &snapshot, driver: &driver, catalog: &self.catalog, race_config: self.race_config.as_ref(), t: &t, random: &mut random };
        self.net.borrow_mut().request(r, &mut env, &mut panels.settings);
        if panels.settings != snapshot {
            if let Err(e) = panels.storage.save_settings(&panels.settings) {
                eprintln!("{}: {e}", crate::product::NAME);
            }
        }
        let view = {
            let mut n = self.net.borrow_mut();
            let mut random = || 0.5;
            let env = crate::net::Env { settings: &panels.settings, driver: &driver, catalog: &self.catalog, race_config: self.race_config.as_ref(), t: &t, random: &mut random };
            n.fill_view(&env);
            n.view.clone()
        };
        self.net_view = view;
    }

    /// A screen in place of the current one, with what it asked as it was made (rooms.js connecting at once,
    /// multiplayer.js's `applyRaceConfig`).
    fn go_screen(&mut self, route: Route) {
        let (_, actions, _) = self.run_menus(|menus, _, ctx| {
            if let Some(m) = menus.as_mut() {
                m.go(route, true, ctx);
            }
        });
        for a in actions {
            match a {
                MenuAction::Net(r) => self.net_request(r),
                MenuAction::Alert(m) => self.alert(&m),
                _ => {}
            }
        }
    }

    /// What the network game asks of the app: a screen, a message, a race, the clipboard.
    fn net_outs(&mut self) {
        let outs = self.net.borrow_mut().take_out();
        for o in outs {
            match o {
                crate::net::NetOut::Go(route) => self.go_screen(route),
                crate::net::NetOut::Alert(text) => self.alert(&text),
                crate::net::NetOut::Remount => {
                    if let Err(e) = self.remount() {
                        self.alert(&e);
                    }
                }
                crate::net::NetOut::StartRace(req) => {
                    if let Some(t) = self.net_test.as_mut() {
                        t.raced();
                    }
                    if matches!(self.phase, Phase::Menus) {
                        self.start_loading(*req);
                    }
                }
                crate::net::NetOut::Copy(text) => {
                    if let Some(p) = self.panels.as_mut() {
                        p.copy = Some(text);
                    }
                }
            }
        }
    }

    /// A message over the menus (`showAlert`), on their next frame.
    fn alert(&mut self, message: &str) {
        self.alerts.push(message.to_string());
    }

    /// A tag in the message table in force (`t`), `<<n>>` filled.
    fn t(&self, tag: &str, args: &[&str]) -> String {
        self.panels.as_ref().map(|p| p.strings().t(tag, args)).unwrap_or_else(|| omc_rules::strings::fill(tag, args))
    }

    fn tr(&self, tag: &str) -> String {
        self.t(tag, &[])
    }

    /// `showAlert(t, t(tag, ...))`.
    fn alert_tag(&mut self, tag: &str, args: &[&str]) {
        let text = self.t(tag, args);
        self.alert(&text);
    }

    fn panel_action(&mut self, a: PanelAction, _event_loop: &ActiveEventLoop) {
        match a {
            PanelAction::JukeboxCommand(c) => {
                if let Some(m) = self.menu_sound.as_mut() {
                    m.jukebox_command(c);
                }
            }
            PanelAction::Go(s) => {
                let route = match s {
                    PanelScreen::WinnersCircle => Route::Results,
                    PanelScreen::HallOfFame => Route::Hall { track: None, selected: None },
                    PanelScreen::Start => Route::Start,
                    PanelScreen::About => Route::About,
                };
                let replace = route == Route::Start;
                self.run_menus(|menus, _, ctx| {
                    if let Some(m) = menus.as_mut() {
                        m.go(route, replace, ctx);
                    }
                });
            }
            PanelAction::Remount => {
                if let Err(e) = self.remount() {
                    self.alert(&e);
                }
            }
            PanelAction::ImportGameSaves(paths) => {
                let lines = self.import_game_saves(&paths);
                self.alert(&lines.join("\n"));
            }
            PanelAction::ExportGameSaves(folder) => {
                let m = self.export_game_saves(&folder);
                self.alert(&m);
            }
            // Load race (Options, Game): the saved race started where it was left (`loadRace`).
            PanelAction::LoadRace(path) => match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| crate::saved_races::load(&b, &self.catalog)) {
                Ok((req, saved)) => {
                    self.side.resume = Some(saved);
                    self.start_loading(req);
                }
                Err(e) => {
                    let e = self.tr(&e);
                    self.alert_tag("The race could not be loaded: <<1>>", &[&e]);
                }
            },
            // Options, Instant Replay: a saved replay played on its track.
            PanelAction::Replay(path) => match crate::replay::load_rpl_file(&path) {
                Ok((r, conditions)) => self.start_replay(r, None, None, None, None, 1.0, conditions),
                Err(e) => self.alert(&e),
            },
            PanelAction::ToggleVr => {
                if self.renderer.as_ref().is_some_and(|r| r.xr_active()) {
                    self.leave_vr();
                } else {
                    self.enter_vr();
                }
            }
            _ => {}
        }
    }

    /// Options, Data: the game's `player.pro` and `MTM2 High Scores` added to the drivers and the Hall of Fame
    /// (`game/mtm2-saves.js`).
    fn import_game_saves(&mut self, paths: &[PathBuf]) -> Vec<String> {
        use omc_rules::mtm2_saves::{drivers_from_player_pro, merge_drivers, merge_high_scores};
        let mut lines = Vec::new();
        let today = crate::storage::iso_now()[..10].to_string();
        let strings = self.panels.as_ref().map(|p| p.strings()).unwrap_or_default();
        let t = |tag: &str, args: &[&str]| strings.t(tag, args);
        let Some(data) = self.data.as_mut() else { return lines };
        for p in paths {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Ok(bytes) = std::fs::read(p) else {
                lines.push(t("<<1>> could not be read.", &[&name]));
                continue;
            };
            if let Some(pro) = openphotex::mtm::player_pro::parse_mtm_player_pro(&bytes) {
                let (added, kept) = merge_drivers(&mut data.profiles, drivers_from_player_pro(&pro, &self.catalog.trucks));
                data.dirty.profiles = true;
                // options-panel.js `importGameSaves`'s lines.
                lines.push(t("<<1>>: <<2>> drivers added.", &[&name, &added.len().to_string()]));
                if !kept.is_empty() {
                    lines.push(t("Already here, kept as they are: <<1>>.", &[&kept.join(", ")]));
                }
            } else if let Some(boards) = openphotex::mtm::high_scores::parse_mtm_high_scores(&bytes) {
                let (added, skipped) = merge_high_scores(&mut data.hall, &boards, &self.catalog, &today);
                data.dirty.hall = true;
                lines.push(t("<<1>>: <<2>> Hall of Fame entries added.", &[&name, &added.to_string()]));
                if !skipped.is_empty() {
                    lines.push(t("Tracks not installed: <<1>>.", &[&skipped.join(", ")]));
                }
            } else {
                lines.push(t("<<1>> is not a Monster Truck Madness 2 player.pro or MTM2 High Scores file.", &[&name]));
            }
        }
        self.save_data();
        lines
    }

    /// Options, Data: the drivers and the Hall of Fame written as the game's two files.
    fn export_game_saves(&mut self, folder: &Path) -> String {
        use omc_rules::mtm2_saves::{high_scores_from_hall, player_pro_from_profiles};
        let Some(data) = self.data.as_ref() else { return String::new() };
        let pro_path = folder.join("player.pro");
        let previous = std::fs::read(&pro_path).ok().and_then(|b| openphotex::mtm::player_pro::parse_mtm_player_pro(&b));
        let (selected, drivers) = player_pro_from_profiles(&data.profiles, &self.catalog, previous.as_ref());
        let pro = openphotex::mtm::player_pro::write_mtm_player_pro(Some(selected), &drivers);
        let scores = openphotex::mtm::high_scores::write_mtm_high_scores(&high_scores_from_hall(&data.hall, &self.catalog));
        let r = std::fs::write(&pro_path, pro).and_then(|_| std::fs::write(folder.join(openphotex::mtm::high_scores::HIGH_SCORES_FILE), scores));
        match r {
            Ok(()) => self.t("Saved player.pro and MTM2 High Scores in <<1>>.", &[&folder.display().to_string()]),
            Err(e) => format!("{}: {e}", folder.display()),
        }
    }

    /// A race, a replay or a fly-by begins to load: Auto picks the graphics preset again for this machine and a stored
    /// preset writes its switches (race.js, replay.js, fly-by.js `applyGraphics`), and the renderer starts building
    /// the pipelines they ask for while the track is built (`Renderer::prepare_visuals`), for the race's weather where it
    /// begins in (`RenderVisuals::in_weather`: the pools on the ground in a weather that lights the lamps, the rain's and
    /// snow's fields). A race's Random weather is picked before this (`start_loading`); a fly-by's is picked as its
    /// track is built, and its pipelines are made again as it starts where that weather asks for others.
    fn prepare_graphics(&mut self, weather: Option<i32>) {
        let (Some(panels), Some(window), Some(renderer)) = (self.panels.as_mut(), self.window.as_ref(), self.renderer.as_mut()) else { return };
        self.args.override_graphics(&mut panels.settings);
        omc_rules::graphics::apply_graphics(&mut panels.settings, &crate::panels::graphics_hardware(window, renderer.adapter_name()));
        let enhanced = panels.settings.look.as_str() != "classic";
        renderer.prepare_visuals(&omc_render::RenderVisuals::from_settings(&panels.settings, enhanced).in_weather(weather.unwrap_or(0)));
    }

    /// The race asked for, built on a worker thread behind the loading board.
    fn start_loading(&mut self, req: RaceRequest) {
        // Options, Display: Automatic full screen. The race enters it from a windowed menu; leaving the race later, back
        // on a menu screen, returns to a window.
        let enabled = self.panels.as_ref().is_some_and(|p| p.settings.auto_fullscreen);
        let already_fullscreen = self.window.as_ref().is_some_and(|w| w.fullscreen().is_some());
        let can_enter = !self.args.hidden() && !self.renderer.as_ref().is_some_and(|r| r.xr_active());
        if self.auto_fullscreen.race_started(enabled, already_fullscreen, can_enter) {
            if let Some(w) = &self.window {
                w.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
        // A Random weather is picked here, before the build (menu_race.rs picks it the same way where none is given), so
        // the pipelines are prepared for the weather the race begins in (a dark one's pools: VISUALS.md "Cost").
        let mut req = req;
        if req.weather.is_none() {
            if let Some(t) = self.catalog.track(&req.track) {
                let list = omc_rules::weather::allowed_weathers(t.weather_mask);
                let mut seed = self.rng ^ 0x2545_f491_4f6c_dd1d;
                req.weather = Some(list[((xorshift(&mut seed) * list.len() as f64).floor() as usize).min(list.len() - 1)] as u32);
            }
        }
        let weather = req.weather.zip(self.catalog.track(&req.track)).map(|(w, t)| {
            let locked = crate::race_mode::resolve(&req.game_mode, t, req.demo).and_then(|e| e.weather);
            let hour = self.panels.as_ref().map(|p| p.settings.time_of_day).unwrap_or_default();
            crate::menu_race::race_time(&req, hour, t.weather_mask, locked.is_some())
                .scene(locked.map_or_else(|| omc_rules::weather::resolve_weather(w as i32, t.weather_mask), |w| w as i32))
        });
        self.prepare_graphics(weather);
        let (Some(vfs), Some(panels), Some(data)) = (self.vfs.clone(), self.panels.as_ref(), self.data.as_ref()) else { return };
        // A network race runs by the owner's rules over this player's settings, for that race only (race.js
        // `raceRules`, game/host-rules.js `withHostRules`); a Hall of Fame ghost race by the recording's own race
        // conditions (physics, rescue rules, start position: `RaceConditions`), while keeping the live driver's own
        // difficulty.
        let mut settings = omc_rules::host_rules::with_host_rules(&panels.settings, req.net.as_ref().and_then(|n| n.rules.as_ref()));
        if let Some(c) = req.ghost.as_ref().and_then(|g| g.conditions.as_ref()) {
            c.apply_to_ghost_settings(&mut settings);
        }
        let name = data.profiles.current_driver().name.clone();
        let catalog = self.catalog.clone();
        let track = catalog.track(&req.track).cloned();
        let truck_name = catalog.truck_name(&req.truck);
        let (tx, rx) = channel();
        let r = req.clone();
        let mut seed = self.rng ^ 0x5851_f42d_4c95_7f2d;
        let overlap = self.side.overlap.take();
        std::thread::spawn(move || {
            let mut random = move || xorshift(&mut seed);
            let _ = tx.send(menu_race::build_with(&vfs, &catalog, &settings, &name, &r, &mut random, overlap));
        });
        let art = track.as_ref().and_then(|t| ui_art::loading_screen(self.vfs.as_ref()?, &t.race_type)).map(|i| Image::new(next_art_id(), i.width as u32, i.height as u32, i.rgba));
        let strings = panels.strings();
        let (race, skill) = race_and_skill(track.as_ref().map(|t| t.name.as_str()).unwrap_or(""), req.difficulty as i32, &|tag, args| strings.t(tag, args));
        // race.js `showRaceInfo`: each value worded with `t`, and the labels.
        let tr = |tag: &str| strings.tr(tag);
        let physics = omc_rules::settings::resolve_physics(panels.settings.physics, Some(&req.truck), track.as_ref().map(|t| t.game.as_str())).as_str();
        // "Default + MTM Drivetrain": the imported mutators it runs.
        let mode = std::iter::once(tr(if req.free_roam { "Free Roam" } else { "Default" })).chain(self.vfs.as_ref().map(|v| menu_race::mutators_of(v, &panels.settings, &req, physics)).unwrap_or_default().into_iter().map(|m| m.name)).collect::<Vec<_>>().join(" + ");
        let info = race_info_lines(
            &RaceInfo {
                track: track.as_ref().map(|t| t.name.clone()).unwrap_or_default(),
                track_type: track.as_ref().map(|t| t.type_label.clone().unwrap_or_else(|| tr(race_type_name(&t.race_type)))).unwrap_or_default(),
                truck: truck_name,
                mode,
                physics: tr(omc_rules::settings::physics_model(physics).label),
                ai: tr(panels.settings.ai_behaviour.label()),
                cameras: panels.settings.camera_system_id().to_uppercase(),
            },
            &tr,
        );
        let board = Board { info, race, skill, bar: Some((1, LOAD_STEPS)), message: tr(LOAD_MESSAGES[0]) };
        if let Some(r) = self.renderer.as_mut() {
            r.unload_track();
        }
        self.preview.forget();
        self.phase = Phase::Loading(Box::new(Loading { request: req, rx, board, art, began: Instant::now(), race: None, syncing: false }));
    }

    /// The loading board's bar moves through the game's messages while the race builds; once it is built its GPU side
    /// loads behind the board, and the race starts when that is in.
    fn poll_loading(&mut self) {
        if self.poll_sync() {
            return;
        }
        let strings = self.panels.as_ref().map(|p| p.strings()).unwrap_or_default();
        let Phase::Loading(l) = &mut self.phase else { return };
        let k = ((l.began.elapsed().as_secs_f64() / 0.25) as usize).min(LOAD_MESSAGES.len() - 1);
        l.board.bar = Some((k as i64 + 1, LOAD_STEPS));
        // race.js `board.step(t(text))`.
        if !l.syncing {
            l.board.message = strings.tr(LOAD_MESSAGES[k]);
        }
        if l.race.is_some() {
            if self.renderer.as_ref().is_some_and(|r| r.race_load_ready()) {
                self.start_loaded_race();
            }
            return;
        }
        let got = match l.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(strings.tr("The race could not be built.")),
        };
        let net = l.request.net.is_some();
        let loaded = got.and_then(|(race, times, built)| self.load_race(race, times, built));
        let Phase::Loading(l) = &mut self.phase else { return };
        match loaded {
            Ok(race) => {
                l.race = Some(race);
                // A network race waits for every machine to have loaded (the `sync` barrier), behind the board, while
                // its GPU side loads.
                if net {
                    l.syncing = true;
                    l.board.message = format!("{}…", strings.tr("Waiting for other players"));
                    if let Some(g) = self.net.borrow_mut().game.as_mut() {
                        g.session.race_sync(crate::net::now_ms());
                    }
                }
            }
            Err(e) => {
                self.phase = Phase::Menus;
                self.side.fly_by = None;
                eprintln!("{}: {e}", crate::product::NAME);
                self.alert(&e);
            }
        }
    }

    /// The network race's loading barrier (race.js after the build: `await net.link.sync()`; then the host gives the
    /// start positions): the board says who it still waits for. True while it waits.
    fn poll_sync(&mut self) -> bool {
        let Phase::Loading(l) = &mut self.phase else { return false };
        if !l.syncing {
            return false;
        }
        let mut synced = false;
        let mut gone = false;
        {
            let mut n = self.net.borrow_mut();
            match n.game.as_mut() {
                Some(g) => {
                    let strings = self.panels.as_ref().map(|p| p.strings());
                    let tr = |tag: &str| strings.as_ref().map(|s| s.tr(tag)).unwrap_or_else(|| tag.to_string());
                    // The barrier's own news is the board's; the race's events stay for the race.
                    let news = std::mem::take(&mut g.race_news);
                    for e in news {
                        match e {
                            omc_net::game::RaceNews::Waiting { left } => {
                                l.board.message = if left.is_empty() { format!("{}…", tr("Getting ready")) } else { format!("{} ({})…", tr("Waiting for other players"), left.join(", ")) };
                            }
                            omc_net::game::RaceNews::Synced => synced = true,
                            other => g.race_news.push(other),
                        }
                    }
                    if synced && l.request.net.as_ref().is_some_and(|p| p.host) {
                        let (Some(p), Some((_, built))) = (l.request.net.as_ref(), l.race.as_ref()) else { return true };
                        // Indexed by vehicle number, index 0 unused: 9 entries as the classic packet has them, more in
                        // a big room.
                        let classic = p.policy != "smooth";
                        let count = if classic { 9 } else { p.entrants.iter().map(|e| e.vehicle as usize + 1).max().unwrap_or(0).max(9) };
                        let mut positions: Vec<Option<[f64; 3]>> = vec![Some([0.0; 3]); count];
                        for e in &p.entrants {
                            let slot = (e.vehicle as usize).saturating_sub(1);
                            if let (Some(pos), true) = (built.grid.get(slot), (e.vehicle as usize) < count) {
                                positions[e.vehicle as usize] = Some(*pos);
                            }
                        }
                        g.session.race_send_positions(&positions);
                    }
                }
                None => gone = true,
            }
        }
        if gone {
            // The game ended while loading: the menus, where the network game's news leads.
            self.phase = Phase::Menus;
            return true;
        }
        if !synced {
            return true;
        }
        // Every machine has loaded: the race starts once its own GPU side is in (`poll_loading`).
        l.syncing = false;
        false
    }

    /// The race built (`poll_loading`): its own side made, and its GPU side loading behind the board (`App::begin_load`),
    /// with the window, the renderer and the panels still the menus'.
    fn load_race(&mut self, race: Race, times: LoadTimes, built: Built) -> Result<(Box<App>, Built), String> {
        let Phase::Loading(l) = &self.phase else { return Err("the race was not loading".into()) };
        let request = l.request.clone();
        let mut app = self.race_app(race, times, &built, &request)?;
        let (Some(window), Some(renderer)) = (self.window.as_ref(), self.renderer.as_mut()) else { return Err("no window".into()) };
        app.begin_load(window, renderer)?;
        Ok((app, built))
    }

    /// A race built at once (a replay): its GPU side loaded as it starts.
    fn start_race_now(&mut self, race: Race, times: LoadTimes, built: Built, request: RaceRequest) {
        match self.race_app(race, times, &built, &request) {
            Ok(app) => self.start_race(app, built, request),
            Err(e) => self.alert(&e),
        }
    }

    /// The race's own side, made as the menus hand it over: its settings are the menus' until the panels themselves
    /// follow (`start_race`).
    fn race_app(&mut self, mut race: Race, times: LoadTimes, built: &Built, request: &RaceRequest) -> Result<Box<App>, String> {
        let settings = self.panels.as_ref().ok_or("no menus")?.settings.clone();
        // The install's folder for the result videos.
        if let Some(m) = self.menu_sound.as_ref() {
            race.sound.install = m.install();
        }
        let mut args = self.args.clone();
        args.camera_system = settings.camera_system_id().to_string();
        args.backdrops = settings.backdrops;
        args.shot = None;
        args.bench = None;
        let world_ft = race.world_ft;
        let mut app = Box::new(App::new(args, self.launched, race, times));
        app.shell.settings = settings;
        let tournament = self.data.as_ref().and_then(|d| d.tournament.as_ref()).map(|t| t.run.clone());
        let replay_only = self.side.replaying;
        if self.side.replaying {
            self.side.replaying = false;
            app.menu_flow = Some(MenuFlow { replay_only: true, ..Default::default() });
        } else if self.side.fly_by.take().is_some() {
            app.menu_race_from(request, built.clone(), &self.catalog, None);
            if let Some(f) = app.menu_flow.as_mut() {
                f.fly_by = true;
            }
        } else {
            app.menu_race_from(request, built.clone(), &self.catalog, tournament);
            app.resume = self.side.resume.take();
        }
        // Ghost races (Hall of Fame recordings and other recorded runs): each recorded run follows the race's session
        // clock as a see-through (soft) ghost.
        if let Some(g) = request.ghost.as_ref().filter(|_| !replay_only) {
            let model_for = |truck: &str| {
                built
                    .ghost_models
                    .iter()
                    .find(|(t, _)| t.eq_ignore_ascii_case(truck))
                    .or_else(|| built.ghost_models.first())
                    .map_or(0, |(_, m)| *m)
            };
            let mut add = |replay: openphotex::mtm::replay::MtmReplay, truck: &str| {
                let file = replay.vehicles.first().map(|v| v.truck.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| truck.to_string());
                let truck_name = self.catalog.truck_name(&file);
                app.add_ghost(&replay, model_for(truck), world_ft, truck_name);
            };
            let primary = if let Some(text) = &g.replay_text {
                crate::replay::read_replay(text.as_bytes()).ok().map(|(r, _)| r)
            } else {
                self.user.read_hall_replay_file(&g.replay_id).ok().map(|(r, _)| r)
            };
            match primary {
                Some(replay) => add(replay, &g.truck),
                None => eprintln!("{}: the ghost replay could not be read", crate::product::NAME),
            }
            for extra in &g.extra {
                match crate::replay::read_replay(extra.replay_text.as_bytes()) {
                    Ok((replay, _)) => add(replay, &extra.truck),
                    Err(e) => eprintln!("{}: a ghost replay could not be read: {e}", crate::product::NAME),
                }
            }
        }
        Ok(app)
    }

    /// The loaded race starts (`poll_loading`): the window, the renderer and the panels go to it.
    fn start_loaded_race(&mut self) {
        let Phase::Loading(l) = std::mem::replace(&mut self.phase, Phase::Menus) else { return };
        let l = *l;
        if let Some((app, built)) = l.race {
            self.start_race(app, built, l.request);
        }
    }

    fn start_race(&mut self, mut app: Box<App>, built: Built, request: RaceRequest) {
        let (Some(window), Some(renderer), Some(mut panels)) = (self.window.take(), self.renderer.take(), self.panels.take()) else { return };
        // The settings the race's load wrote (the graphics Auto picked for this machine, a stored preset's switches)
        // stay the menus' after the race, as they did when the race wrote them into the panels' own.
        panels.settings = std::mem::take(&mut app.shell.settings);
        app.shell = panels;
        app.vr = std::mem::take(&mut self.vr);
        // race.js and replay.js each make their own FPS counter (`createFpsCounter`): a race starts with a fresh one.
        if let Some(ui) = app.shell.ui.as_mut() {
            ui.fps = omc_ui::panels::fps_counter::FpsCounter::new(app.shell.settings.fps_counter);
        }
        // The menus' mixer goes to the race (its jukebox plays on); the menu music stops.
        app.audio.sound = self.menu_sound.as_mut().and_then(|m| m.take_for_race());
        if let Err(e) = app.attach(window, renderer) {
            eprintln!("{}: {e}", crate::product::NAME);
            self.exit_code = 1;
            return;
        }
        let held: Vec<String> = self.held_keys.drain().collect();
        app.hold_keys(&held);
        let slot = built.player_slot.unwrap_or(0);
        app.watch(slot, if request.demo || request.spectator { Some(4) } else { None });
        // A network race: its glue, its chat and its console (race.js `params.net`).
        if let Some(p) = request.net.clone() {
            app.attach_net(self.net.clone(), p, built.net.clone());
            if let Some(t) = self.net_test.as_mut() {
                t.raced();
                app.net_test_leave = Some(Instant::now() + t.race_time());
            }
        }
        self.phase = Phase::Racing(Box::new(Racing { app, request, built }));
    }

    /// The race left (its end, Escape, a key in the demo): the window back to the menus, the results to their screen.
    fn end_race(&mut self, results: Option<omc_sim::session::RaceView>) {
        let Phase::Racing(mut r) = std::mem::replace(&mut self.phase, Phase::Menus) else { return };
        // The race side's way out (`RaceExit`), and the whole race's replay for the Winner's Circle.
        let flow = r.app.menu_flow.clone().unwrap_or_default();
        if results.is_some() && !flow.replay_only {
            self.side.last_replay = r.app.last_replay();
        }
        let left_race = r.app.left_race();
        let save_replays = r.app.shell.settings.save_hall_replays;
        let human_slot = r.built.player_slot.unwrap_or(0);
        // Time Attack's best lap, banked on leaving (race.js `bankTimeAttack`: `addEntry` then `saveHall`).
        let mut banked_replay = None;
        let mut banked_added = false;
        if let (Some(mut entry), Some(data)) = (r.app.banked.take(), self.data.as_mut()) {
            if save_replays {
                entry.replay = Some(omc_rules::hall_of_fame::replay_id(&entry, &data.hall));
            }
            if omc_rules::hall_of_fame::add_entry(&mut data.hall, entry.clone()).is_some() {
                data.dirty.hall = true;
                banked_added = true;
                banked_replay = entry.replay;
            }
        }
        if let Some(id) = banked_replay {
            self.store_hall_replay(&id, human_slot);
        }
        let detached = r.app.detach();
        self.vr = std::mem::take(&mut r.app.vr);
        // The mixer back to the menus, and their music.
        if let Some(m) = self.menu_sound.as_mut() {
            m.give_back(r.app.audio.sound.take());
        }
        let Some((window, mut renderer)) = detached else { return };
        renderer.unload_track();
        let mut shell = std::mem::replace(&mut r.app.shell, crate::panels::Shell::load());
        // The race's seat is no longer the headset's (Options' Headset tab).
        if let Some(ui) = shell.ui.as_mut() {
            ui.vr_seat_truck = None;
        }
        // The race's laser leaves the panels, and the menus' lasers start over: a trigger or button still held from the
        // race (the throttle at the finish, A on End race) does nothing on their pane until let go.
        shell.laser_gone();
        self.pane_lasers.reset();
        self.panels = Some(shell);
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.ui_state.reset();
        if banked_added {
            self.save_data();
        }
        let pass = r.request.net.as_ref().is_some_and(|n| n.pass);
        if self.race_exit(flow.exit, r.request.tournament, r.request.net.is_some(), pass) {
            return;
        }
        let demo = r.request.demo;
        // A drag weekend's pass goes back to the weekend's screen, not to the Winner's Circle (`race.js` `eventPass`).
        if let Some(pass) = r.request.drag.clone() {
            let got = results.as_ref().map(|view| crate::drag_pass::pass_results(view, &r.built, &pass));
            // An online weekend's: what this machine's trucks made of it goes to the room, and its screen shows the rest.
            if let Some(n) = r.request.net.as_ref() {
                self.net.borrow_mut().weekend_pass_over(n, &pass, got.as_deref());
                self.go_screen(if self.net.borrow().game.is_some() { Route::NetWeekend } else { Route::NetConnect });
                self.net_outs();
                return;
            }
            self.run_menus(|menus, _, ctx| {
                if let (Some(w), Some(got)) = (ctx.data.drag_weekend.as_mut(), got) {
                    omc_rules::drag_weekend::take_pass(w, pass.kind, pass.number, &got, &mut *ctx.random);
                }
                if let Some(m) = menus.as_mut() {
                    m.go(Route::DragEvent, true, ctx);
                }
            });
            return;
        }
        match results {
            Some(view) if !demo => {
                let mut rows = result_rows(&view, &r.built, &self.catalog);
                // An extension supplies the result time shown, its score as shown and the lines under the table
                // (race.js `extensionResultTime`, `extensionResult`).
                if let (Some((m, _)), Some(panels)) = (&r.built.mode, self.panels.as_ref()) {
                    let strings = panels.strings();
                    let t = |tag: &str, args: &[&str]| strings.t(tag, args);
                    let state = view.extension.as_ref();
                    let time = omc_rules::extensions::race_loader::extension_result_time_at(m.id, r.request.laps, state, view.clock);
                    for (i, row) in rows.iter_mut().enumerate() {
                        if let Some(time) = time {
                            row.race_time = time;
                        }
                        if let Some(x) = omc_rules::extensions::race_loader::extension_result(state, i, &t) {
                            row.score_text = x.score_text;
                            row.detail = x.detail;
                        }
                    }
                }
                for row in rows.iter_mut().filter(|row| row.player) {
                    row.left = left_race;
                }
                let mut res = RaceResults { request: r.request.clone(), rows, replay: self.side.last_replay.is_some(), note: None, hall: None, mutators: r.built.mutators.clone() };
                let want_replay = save_replays && self.side.last_replay.is_some();
                let mut taken_entry = None;
                if let Some(data) = self.data.as_mut() {
                    let today = crate::storage::iso_now()[..10].to_string();
                    let taken = take_results_with(data, &self.catalog, &res, &today, want_replay);
                    res.note = taken.note;
                    res.hall = taken.hall;
                    taken_entry = taken.entry;
                }
                if let Some(entry) = taken_entry {
                    if let Some(id) = entry.replay {
                        self.store_hall_replay(&id, human_slot);
                    }
                }
                self.save_data();
                self.results = Some(res);
                self.run_menus(|menus, _, ctx| {
                    if let Some(m) = menus.as_mut() {
                        m.show_results(ctx);
                    }
                });
            }
            // A demo that ran to its end: the next one, on another track.
            Some(_) => {
                let (_, actions, _) = self.run_menus(|menus, _, ctx| {
                    if let Some(m) = menus.as_mut() {
                        m.go_demo(ctx);
                    }
                });
                for a in actions {
                    if let MenuAction::StartRace(req) = a {
                        self.start_loading(req);
                    }
                }
            }
            None => {}
        }
    }

    /// Enters VR mode (Mock if `--vr-mock`, else OpenXR on the existing or recreated Vulkan device).
    fn enter_vr(&mut self) {
        let scale = self.panels.as_ref().map_or(1.0, |p| p.settings.vr.render_scale);
        if self.args.vr_mock {
            if let Some(r) = self.renderer.as_mut() {
                r.enter_mock_xr(scale);
            }
            self.headset_switched();
            return;
        }
        let has_bridge = self.renderer.as_ref().is_some_and(|r| r.has_openxr_bridge());
        if has_bridge {
            let res = self.renderer.as_mut().unwrap().enter_openxr(scale);
            match res {
                Ok(()) => self.headset_switched(),
                Err(e) => self.alert(&format!("{}: {e}", self.tr("VR did not start"))),
            }
            return;
        }
        // Renderer was created without the OpenXR Vulkan bridge (e.g. DX12 or plain desktop):
        // recreate it on the existing window with `XrMode::OpenXr`. The desktop renderer goes first, and its surface
        // with it: a second Vulkan surface configured on the window while the first still is gives the window a second
        // tearing control (V-sync off) or FIFO object (on), a Wayland protocol error, and the compositor drops the
        // game's connection (every surface lost; the next `configure` stopped the game with "Surface does not support
        // the adapter's queue family"). Should the headset's not open, the desktop's is opened again.
        let Some(window) = self.window.clone() else { return };
        let (filtered, shader_cache) = self
            .panels
            .as_ref()
            .map(|p| (p.settings.look.as_str() != "classic", p.settings.pipeline_cache))
            .unwrap_or((true, true));
        self.preview.forget();
        // A race loading behind the board loads again on the new renderer.
        let mut loading = None;
        if let Some(mut old) = self.renderer.take() {
            loading = old.cancel_race_load();
            old.wait_idle();
        }
        let open = |xr| crate::app::open_renderer_on_window(window.clone(), &self.args, filtered, shader_cache, None, xr, scale);
        let (renderer, failed) = match open(omc_render::xr::XrMode::OpenXr) {
            Ok(r) => (Some(r), None),
            Err(e) => match open(omc_render::xr::XrMode::Off) {
                Ok(r) => (Some(r), Some(e)),
                Err(again) => {
                    eprintln!("{}: {again}", crate::product::NAME);
                    (None, Some(e))
                }
            },
        };
        if let Some(r) = renderer {
            if let Some(panels) = self.panels.as_mut() {
                panels.attach(&window, &r);
                if let Some(ui) = panels.ui.as_mut() {
                    ui.vr_available = self.vr_available;
                }
            }
            self.renderer = Some(r);
        }
        if let (Some(load), Some(r)) = (loading, self.renderer.as_mut()) {
            r.begin_race_load(load);
        }
        self.headset_switched();
        if let Some(e) = failed {
            self.alert(&format!("{}: {e}", self.tr("VR did not start")));
        }
    }

    /// Leaves VR mode and returns to the flat desktop menus.
    fn leave_vr(&mut self) {
        if let Some(r) = self.renderer.as_mut() {
            r.leave_xr();
        }
        self.headset_switched();
    }

    /// The headset came on or went off: the menus' truck previews load again for the pictures now drawn (the eyes' or
    /// the window's), the lasers start over, and the window's menus are drawn again whatever they show.
    fn headset_switched(&mut self) {
        self.preview.forget();
        if let (Some(r), Phase::Menus) = (self.renderer.as_mut(), &self.phase) {
            r.unload_track();
        }
        self.pane_lasers.reset();
        if let Some(p) = self.panels.as_mut() {
            p.laser_gone();
        }
        self.vr.drop_lasers();
        self.cursor = None;
        self.input = Input::default();
        self.idle.shown = None;
        self.idle.force = true;
    }
}

/// What the race side hands the screens between races (`app`, `saved_races`, `replay_race`).
#[derive(Default)]
struct RaceSide {
    /// A loaded race's state and its trucks' crash codes, put back once it runs (Load race).
    resume: Option<(omc_rules::saved_race::SavedRaceState, Vec<u32>)>,
    /// The ground tiles' overlap for the next race (the console's `overlap`).
    overlap: Option<bool>,
    /// The last race's whole replay (race.js `context.lastReplay`).
    last_replay: Option<crate::replay::ReplayFile>,
    /// The race being loaded is a replay from the menus.
    replaying: bool,
    /// The race being started is a fly-by on this track.
    fly_by: Option<String>,
}

impl Game {
    /// A race left another way than its end (race.js `leave`, `restart`, `tourney`); true when it was.
    fn race_exit(&mut self, exit: Option<crate::app::RaceExit>, tournament: bool, net: bool, pass: bool) -> bool {
        use crate::app::RaceExit;
        let Some(exit) = exit else { return false };
        match exit {
            RaceExit::Restart(req, overlap) => {
                self.side.overlap = overlap;
                self.start_loading(*req);
            }
            RaceExit::Leave if net => {
                // Out of a network race, back to the game's screen (race.js `leave`); Connect when the game is over.
                let route = if self.net.borrow().game.is_none() { Route::NetConnect } else if pass { Route::NetWeekend } else { Route::Multiplayer };
                self.go_screen(route);
                self.net_outs();
            }
            RaceExit::Leave => {
                let route = if tournament { Route::Tournament } else { Route::Races };
                self.run_menus(|menus, _, ctx| {
                    if let Some(m) = menus.as_mut() {
                        m.go(route, true, ctx);
                    }
                });
            }
            RaceExit::FlyBy(track, weather, overlap) => self.start_fly_by(&track, weather, overlap),
            RaceExit::Tourney(to) => {
                self.run_menus(|menus, _, ctx| {
                    if let Some(t) = ctx.data.tournament.as_mut() {
                        t.run.goto_event(to);
                        ctx.data.dirty.run = true;
                    }
                    if let Some(m) = menus.as_mut() {
                        m.go(Route::Tournament, true, ctx);
                    }
                });
                self.save_data();
            }
        }
        true
    }

    /// Fly-by on a track (`fly-by.js`): the weather asked for as the track allows it, or Random.
    fn start_fly_by(&mut self, track: &str, weather: Option<i32>, overlap: Option<bool>) {
        let Some(t) = self.catalog.track(track).cloned() else { return self.alert_tag("<<1>> is not installed.", &[track]) };
        let weather = match weather {
            Some(w) => omc_rules::weather::resolve_weather(w, t.weather_mask),
            None => {
                let list = omc_rules::weather::allowed_weathers(t.weather_mask);
                list[((xorshift(&mut self.rng) * list.len() as f64) as usize).min(list.len() - 1)]
            }
        };
        let hour = self.panels.as_ref().map(|p| p.settings.time_of_day.for_track(t.weather_mask)).unwrap_or_default();
        self.prepare_graphics(Some(hour.scene(weather)));
        let (Some(vfs), Some(panels)) = (self.vfs.clone(), self.panels.as_ref()) else { return };
        let settings = panels.settings.clone();
        let request = RaceRequest {
            track: t.key().to_string(),
            mode: t.race_type.clone(),
            laps: 1,
            difficulty: 1,
            opponents: Vec::new(),
            weather: Some(weather.max(0) as u32),
            free_roam: true,
            truck: String::new(),
            setup: None,
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode: String::new(),
            ghost: None,
        };
        let built = Built { entrants: Vec::new(), player_slot: None, sit_text: None, laps: 1, tile_overlap: overlap.unwrap_or(true), grid: Vec::new(), net: Vec::new(), mode: None, mutators: Vec::new(), ghost_models: Vec::new() };
        // Built on a worker thread behind the loading board, as a race; a fly-by has no skill.
        let strings = panels.strings();
        let (race, _) = race_and_skill(&t.name, -1, &|tag, args| strings.t(tag, args));
        let board = Board { info: Vec::new(), race, skill: String::new(), bar: Some((1, LOAD_STEPS)), message: strings.tr(LOAD_MESSAGES[0]) };
        let art = ui_art::loading_screen(&vfs, &t.race_type).map(|i| Image::new(next_art_id(), i.width as u32, i.height as u32, i.rgba));
        self.side.fly_by = Some(t.key().to_string());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::fly_by::build(&vfs, &settings, &t, weather, overlap).map(|(race, times)| (race, times, built)));
        });
        if let Some(r) = self.renderer.as_mut() {
            r.unload_track();
        }
        self.preview.forget();
        self.phase = Phase::Loading(Box::new(Loading { request, rx, board, art, began: Instant::now(), race: None, syncing: false }));
    }

    /// Save the human-driven truck (`slot`) of the last race's replay for the Hall of Fame entry whose replay key is
    /// `id`; a missing recording or a failed write clears the entry's replay link, so the Hall of Fame shows no replay.
    /// A written file is kept even if its metadata cannot be read back, and never overwrites an existing replay.
    fn store_hall_replay(&mut self, id: &str, slot: usize) {
        let requested = id;
        let referenced: Vec<String> = self
            .data
            .as_ref()
            .into_iter()
            .flat_map(|d| d.hall.entries.iter().filter_map(|e| e.replay.clone()))
            .filter(|r| r != requested)
            .collect();
        let id = self.user.free_hall_replay_id(requested, &referenced);
        let (single, conditions) = match self.side.last_replay.as_ref() {
            Some(f) => (omc_rules::replay::human_truck_replay(&f.replay, slot), f.conditions.clone()),
            None => (None, None),
        };
        let written = single
            .filter(|r| !r.records.is_empty())
            .is_some_and(|r| {
                if let Err(e) = self.user.write_hall_replay_with_conditions(&id, &r, conditions.as_ref()) {
                    eprintln!("{}: {e}", crate::product::NAME);
                    false
                } else {
                    true
                }
            });
        if let Some(data) = self.data.as_mut() {
            if id != requested {
                for e in data.hall.entries.iter_mut().filter(|e| e.replay.as_deref() == Some(requested)) {
                    e.replay = Some(id.clone());
                }
            }
            if written {
                if let Some(info) = self.user.hall_replay_info(&id) {
                    data.hall_replays.insert(id.clone(), info);
                } else {
                    // The file was written: do not drop its link or let pruning delete it just because metadata
                    // could not be read back.
                    data.hall_replays.remove(&id);
                }
            } else {
                data.hall_replays.remove(&id);
                for e in data.hall.entries.iter_mut().filter(|e| e.replay.as_deref() == Some(id.as_str())) {
                    e.replay = None;
                }
            }
        }
    }

    /// A live race against a saved Hall of Fame recording as a see-through ghost (`MenuAction::HallRace`): the
    /// entry's track, mode, laps, truck and race conditions, with the recorded human-driven truck.
    fn start_hall_race(&mut self, id: &str) {
        let (replay, conditions) = match self.user.read_hall_replay_file(id) {
            Ok(r) => r,
            Err(_) => return self.alert_tag("There is no replay to show.", &[]),
        };
        let Some(entry) = self.data.as_ref().and_then(|d| d.hall.entries.iter().find(|e| e.replay.as_deref() == Some(id)).cloned()) else {
            return self.alert_tag("There is no replay to show.", &[]);
        };
        let Some(track) = self.catalog.track(&entry.track).cloned() else {
            return self.alert_tag("<<1>> is not installed.", &[&entry.track]);
        };
        let mode = if entry.is_time_attack() || entry.mode.is_empty() { track.race_type.clone() } else { entry.mode.clone() };
        let game_mode = if entry.is_time_attack() { "time-attack".to_string() } else { String::new() };
        let laps = entry.ghost_race_laps();
        // A ghost race uses the live driver's own skill level, not the recording's: a Rookie racing a Professional
        // ghost stays Rookie, and a Professional racing a Rookie ghost keeps the Professional handling and grip.
        let difficulty = self.data.as_ref().map_or(1, |d| d.settings.difficulty);
        // The player races with the truck and Garage setup they chose in Driver Check-in and the Garage, not the
        // recorded entry's truck; only the ghost itself keeps the recorded truck's model.
        let (truck, setup) = match self.data.as_ref() {
            Some(d) => {
                let driver = d.profiles.current_driver();
                let last = driver.last_truck.as_deref();
                let truck = self
                    .catalog
                    .trucks
                    .iter()
                    .find(|t| !t.hidden && Some(t.file.as_str()) == last)
                    .or_else(|| self.catalog.trucks.iter().find(|t| !t.hidden))
                    .map(|t| t.file.clone())
                    .unwrap_or_else(|| entry.truck.clone());
                (truck, Some(driver.garage.clone()))
            }
            None => (entry.truck.clone(), None),
        };
        let ghost_truck = replay.vehicles.first().map(|v| v.truck.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| truck.clone());
        let request = RaceRequest {
            track: entry.track.clone(),
            mode,
            laps,
            difficulty,
            opponents: Vec::new(),
            weather: Some(replay.weather.max(0.0) as u32),
            free_roam: false,
            truck,
            setup,
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: None,
            game_mode,
            ghost: Some(GhostRaceParams { replay_id: id.to_string(), truck: ghost_truck, conditions, replay_text: None, extra: Vec::new() }),
        };
        // A ghost race starts outside the normal Races flow: leave Hall off the stack beneath the Winner's Circle, or
        // its Hall of Fame link / Continue would walk back into a second Hall instead of the normal race screens.
        self.run_menus(|menus, _, ctx| {
            if let Some(m) = menus.as_mut() {
                m.reset_to(Route::Races, ctx);
            }
        });
        self.start_loading(request);
    }

    /// A replay played on its track from the menus (the Winner's Circle's or Options' Instant Replay).
    fn start_replay(
        &mut self, replay: openphotex::mtm::replay::MtmReplay, track: Option<String>, names: Option<Vec<String>>, extension: Option<serde_json::Value>, surface_boxes: Option<Vec<usize>>, truck_scale: f64,
        conditions: Option<omc_rules::race_conditions::RaceConditions>,
    ) {
        self.prepare_graphics(Some(replay.weather as i32));
        let (Some(vfs), Some(panels)) = (self.vfs.clone(), self.panels.as_ref()) else { return };
        let settings = panels.settings.clone();
        // The race's own track, else the one a saved replay names, which is its file alone.
        let tracks = &self.catalog.tracks;
        let track = track.and_then(|k| omc_rules::catalog::track_by_key(tracks, &k)).or_else(|| omc_rules::catalog::replay_track(tracks, &replay.level)).cloned();
        match crate::replay_race::build(&vfs, &settings, replay, track.as_ref(), names, extension, surface_boxes, truck_scale, conditions) {
            Ok((race, times)) => {
                if let Some(r) = self.renderer.as_mut() {
                    r.unload_track();
                }
                self.preview.forget();
                self.side.replaying = true;
                let request = self.results.as_ref().map(|r| r.request.clone()).unwrap_or_else(|| RaceRequest {
                    track: String::new(),
                    mode: String::new(),
                    laps: 1,
                    difficulty: 1,
                    opponents: Vec::new(),
                    weather: None,
                    free_roam: false,
                    truck: String::new(),
                    setup: None,
                    demo: false,
                    spectator: false,
                    tournament: false,
                    ai_speed: None,
                    drag: None,
                    net: None,
                    game_mode: String::new(),
                    ghost: None,
                });
                let built = Built { entrants: Vec::new(), player_slot: None, sit_text: None, laps: 1, tile_overlap: true, grid: Vec::new(), net: Vec::new(), mode: None, mutators: Vec::new(), ghost_models: Vec::new() };
                self.start_race_now(race, times, built, request);
            }
            Err(e) => self.alert(&e),
        }
    }
}

/// The race's rows as the Winner's Circle takes them, in grid order (`race.js` `leave`).
fn result_rows(view: &omc_sim::session::RaceView, built: &Built, catalog: &Catalog) -> Vec<ResultRow> {
    view.trucks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let e = built.entrants.get(i);
            let file = e.map(|e| e.file.clone()).unwrap_or_default();
            ResultRow {
                place: t.place,
                name: e.map(|e| e.name.clone()).unwrap_or_else(|| format!("Truck {}", i + 1)),
                truck_name: catalog.truck_name(&file),
                file,
                player: Some(i) == built.player_slot,
                score: t.score,
                finished: t.finished,
                race_time: t.race_time,
                laps: t.laps,
                best: t.best,
                led: t.led,
                dq: t.dq.is_some(),
                rerun: t.rerun,
                penalty_ms: t.penalty_ms,
                lost_on_penalties: t.lost_on_penalties,
                left: false,
                score_text: None,
                detail: Vec::new(),
            }
        })
        .collect()
}

/// The menus' frame as the renderer's 2D layer.
fn to_layer(d: &DrawList) -> Layer2d {
    let q = |x: &omc_ui::bitmap::draw::Quad| Sprite { rotate_ccw: x.rotate_ccw, image: x.image, src: x.src, dst: x.dst, color: x.color, smooth: x.smooth, clip: x.clip };
    Layer2d {
        images: d.images.iter().map(|i| SpriteImage { id: i.id, width: i.width, height: i.height, rgba: i.rgba.clone() }).collect(),
        under: d.under.iter().map(q).collect(),
        over: d.over.iter().map(q).collect(),
        world_viewport: d.world_viewport,
        clear: d.clear,
    }
}

/// The Web Page button: the browser.
fn open_url(url: &str) {
    let cmd = if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else if cfg!(windows) {
        ("cmd", vec!["/C", "start", "", url])
    } else {
        ("xdg-open", vec![url])
    };
    let _ = std::process::Command::new(cmd.0).args(cmd.1).spawn();
}

/// A key as the menus read it.
fn menu_key(code: KeyCode, shift: bool) -> Option<Key> {
    Some(match code {
        KeyCode::ArrowUp => Key::Arrow(Dir::Up),
        KeyCode::ArrowDown => Key::Arrow(Dir::Down),
        KeyCode::ArrowLeft => Key::Nav(NavPress::Move(Dir::Left)),
        KeyCode::ArrowRight => Key::Nav(NavPress::Move(Dir::Right)),
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Nav(NavPress::Accept),
        KeyCode::Escape => Key::Escape,
        KeyCode::Tab if shift => Key::ShiftTab,
        KeyCode::Tab => Key::Tab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        _ => return None,
    })
}

impl ApplicationHandler for Game {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() || !matches!(self.phase, Phase::Menus) {
            return;
        }
        event_loop.set_control_flow(ControlFlow::Poll);
        if let Err(e) = self.open(event_loop) {
            eprintln!("{}: {e}", crate::product::NAME);
            self.exit_code = 1;
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Phase::Racing(r) = &mut self.phase {
            // The race draws the window: the menus draw their next frame whatever it shows.
            self.idle.shown = None;
            let redraw = matches!(event, WindowEvent::RedrawRequested);
            r.app.window_event(event_loop, id, event);
            if redraw {
                let left = r.app.menu_flow.as_ref().is_some_and(|f| f.left || f.exit.is_some());
                let over = r.app.race_over().cloned();
                if left {
                    self.end_race(None);
                } else if over.is_some() {
                    self.end_race(over);
                }
            }
            return;
        }
        // Anything but the frame itself wakes idle menus; a new size, or the window shown again, is drawn whatever the
        // menus show.
        if let WindowEvent::KeyboardInput { event, .. } = &event {
            if let PhysicalKey::Code(code) = event.physical_key {
                let name = crate::app::key_code_name(code);
                if event.state == ElementState::Pressed {
                    self.held_keys.insert(name);
                } else {
                    self.held_keys.remove(&name);
                }
            }
        }
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.idle.wake(&mut self.pacer);
        }
        if matches!(event, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(_) | WindowEvent::Focused(_)) {
            self.idle.force = true;
        }
        // In the headset the window shows the eyes: its mouse is not the menus' (the lasers are, `vr_pane`), but for the
        // mock headset's look and trigger.
        let headset = self.renderer.as_ref().is_some_and(|r| r.xr_active());
        let mouse = matches!(event, WindowEvent::CursorMoved { .. } | WindowEvent::CursorEntered { .. } | WindowEvent::CursorLeft { .. } | WindowEvent::MouseInput { .. });
        let taken = match (self.panels.as_mut(), self.window.as_ref()) {
            (Some(p), Some(w)) if !(headset && mouse) => p.on_window_event(w, &event, self.modifiers),
            _ => false,
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) {
                    r.resize(size.width, size.height, w.scale_factor());
                }
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let (Some(r), Some(w)) = (self.renderer.as_mut(), self.window.as_ref()) {
                    let s = w.inner_size();
                    r.resize(s.width, s.height, scale_factor);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::Focused(false) => self.held_keys.clear(),
            WindowEvent::CursorMoved { position, .. } => {
                if self.vr_mouse_held && self.renderer.as_ref().is_some_and(|r| r.xr_is_mock()) {
                    if let Some(prev) = self.window_cursor {
                        self.vr.mock_yaw -= (position.x as f32 - prev[0]) * 0.005;
                        self.vr.mock_pitch = (self.vr.mock_pitch - (position.y as f32 - prev[1]) * 0.005).clamp(-1.2, 1.2);
                        if let Some(r) = self.renderer.as_mut() {
                            r.xr_set_mock_pose([0.0; 3], self.vr.mock_yaw, self.vr.mock_pitch);
                        }
                    }
                }
                self.window_cursor = Some([position.x as f32, position.y as f32]);
                if !headset {
                    self.cursor = self.window_cursor;
                }
                if self.input.down { self.input.drag_path.push(self.cursor); }
            }
            WindowEvent::CursorLeft { .. } => {
                self.window_cursor = None;
                if !headset {
                    self.cursor = None;
                }
                if self.input.down { self.input.drag_path.push(None); }
                self.vr_mouse_held = false;
            }
            // A key or a click skips a start video, Escape the rest of them.
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed && !event.repeat && self.menu_sound.as_ref().is_some_and(|m| m.video_playing()) => {
                if let Some(m) = self.menu_sound.as_mut() {
                    m.video_key(event.physical_key == PhysicalKey::Code(KeyCode::Escape));
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } if self.menu_sound.as_ref().is_some_and(|m| m.video_playing()) => {
                if let Some(m) = self.menu_sound.as_mut() {
                    m.video_key(false);
                }
            }
            _ if taken => {}
            WindowEvent::MouseInput { state, button, .. } if headset => {
                if button == MouseButton::Left {
                    self.vr_mouse_held = state == ElementState::Pressed;
                } else if let (MouseButton::Right, Some(r)) = (button, self.renderer.as_mut()) {
                    r.xr_set_mock_trigger(state == ElementState::Pressed);
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.vr_mouse_held = state == ElementState::Pressed;
                self.input.down = state == ElementState::Pressed;
                if state == ElementState::Pressed {
                    self.input.pressed = true;
                    self.input.drag_path.clear();
                }
                self.input.drag_path.push(self.cursor);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.input.wheel += match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32) / 40.0,
                };
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let command = self.modifiers.control_key() || self.modifiers.super_key();
                if let PhysicalKey::Code(code) = event.physical_key {
                    // The desktop's own: quit (Cmd+Q, Alt+F4), full screen (F11, Alt+Enter).
                    if (self.modifiers.super_key() && code == KeyCode::KeyQ) || (self.modifiers.alt_key() && code == KeyCode::F4) {
                        event_loop.exit();
                        return;
                    }
                    if !event.repeat && (code == KeyCode::F11 || (self.modifiers.alt_key() && code == KeyCode::Enter)) {
                        if let Some(w) = &self.window {
                            w.set_fullscreen(if w.fullscreen().is_some() { None } else { Some(winit::window::Fullscreen::Borderless(None)) });
                        }
                        return;
                    }
                    if let Some(k) = menu_key(code, self.modifiers.shift_key()) {
                        self.input.keys.push(k);
                    }
                }
                if let Some(t) = event.text.as_ref().filter(|_| !command) {
                    self.input.text.extend(t.chars().filter(|c| !c.is_control()));
                }
            }
            WindowEvent::RedrawRequested => {
                if self.renderer.as_ref().is_some_and(|r| r.xr_active()) {
                    self.menus_frame(event_loop);
                } else {
                    let hz = self.window.as_ref().and_then(|w| crate::app::refresh_hz(w));
                    let limit = self.menu_interval_ms(hz);
                    if self.pacer.take(limit, self.launched) {
                        self.menus_frame(event_loop);
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match &mut self.phase {
            Phase::Racing(r) => r.app.about_to_wait(event_loop),
            _ => {
                if let Some(w) = &self.window {
                    if self.renderer.as_ref().is_some_and(|r| r.xr_active()) {
                        event_loop.set_control_flow(ControlFlow::Poll);
                        w.request_redraw();
                    } else {
                        let limit = self.menu_interval_ms(crate::app::refresh_hz(w));
                        let hidden = self.renderer.as_ref().is_some_and(|r| r.surface_hidden());
                        self.pacer.ask(limit, self.launched, event_loop, w, hidden);
                    }
                }
            }
        }
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if let Phase::Racing(r) = &mut self.phase {
            r.app.exiting(event_loop);
            self.exit_code = r.app.exit_code;
        }
        self.save_data();
        if let Some(r) = &self.renderer {
            r.wait_idle();
        }
        crate::storage::save_pipeline_cache();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_menus_draw_only_a_new_picture() {
        let quad = omc_ui::bitmap::draw::Quad { rotate_ccw: false, image: 1, src: [0.0; 4], dst: [0.0, 0.0, 10.0, 10.0], color: [255; 4], smooth: false, clip: None };
        let image = Image::new(1, 1, 1, vec![0; 4]);
        let list = |dst_x: f32, img: &Image| {
            let mut d = DrawList::default();
            d.use_image(img);
            d.over.push(omc_ui::bitmap::draw::Quad { dst: [dst_x, 0.0, 10.0, 10.0], ..quad });
            d
        };
        let a = MenuPicture::of(list(0.0, &image), (640, 480));
        assert!(a == MenuPicture::of(list(0.0, &image), (640, 480)));
        assert!(a != MenuPicture::of(list(1.0, &image), (640, 480)), "a quad moved");
        assert!(a != MenuPicture::of(list(0.0, &image), (800, 600)), "the window resized");
        assert!(a != MenuPicture::of(list(0.0, &Image::new(1, 1, 1, vec![9; 4])), (640, 480)), "new pixels under the same id");
        let mut idle = MenuIdle::default();
        let now = Instant::now();
        assert!(idle.idle(now), "idle until something happens");
        idle.wake(&mut crate::app::FramePacer::default());
        assert!(!idle.idle(Instant::now()));
        assert!(idle.idle(Instant::now() + std::time::Duration::from_secs_f64(MENU_ACTIVE_S + 0.1)));
    }

    #[test]
    fn remounted_art_gets_new_image_ids() {
        let mut a = ArtCache::new(PodSet::new(Vec::new()));
        let mut b = ArtCache::new(PodSet::new(Vec::new()));
        let load = |_: &PodSet| Some(omc_assets::image::Image { width: 1, height: 1, rgba: vec![0; 4] });
        let first = a.image("x".into(), load).unwrap();
        let same = a.image("x".into(), load).unwrap();
        let remounted = b.image("x".into(), load).unwrap();
        assert_eq!(first.id, same.id);
        assert_ne!(first.id, remounted.id);
    }

    #[test]
    fn screens_by_name() {
        assert_eq!(route_named("race-select"), Some(Route::Races));
        assert_eq!(route_named("hall"), Some(Route::Hall { track: None, selected: None }));
        assert_eq!(route_named("nope"), None);
        assert_eq!(opening_route(None, None, false), Route::Start);
        assert_eq!(opening_route(None, None, true), Route::Drivers, "Skip start screen opens Driver Check-in");
        assert_eq!(opening_route(None, Some("start"), true), Route::Start, "--menu still picks the screen");
        assert_eq!(opening_route(None, Some("races"), true), Route::Races);
        assert_eq!(opening_route(Some(("ABC123".into(), "host".into())), Some("start"), true), Route::Rooms { invite: Some(("ABC123".into(), "host".into())) });
        assert!(matches!(menu_key(KeyCode::Escape, false), Some(Key::Escape)));
        assert_eq!(menu_key(KeyCode::Tab, true), Some(Key::ShiftTab));
    }

    #[test]
    fn automatic_full_screen_enters_from_windowed_menus_and_leaves_after_the_race() {
        let mut a = AutoFullscreen::default();
        assert!(a.race_started(true, false, true), "windowed menu enters full screen");
        assert!(!a.race_started(true, true, true), "a restart keeps the race's full screen");
        assert!(a.left_race(true), "the first menu frame returns to a window");
        assert_eq!(a, AutoFullscreen::default());

        // Off: the manual Fullscreen button and F11 are left alone.
        let mut a = AutoFullscreen::default();
        assert!(!a.race_started(false, false, true));
        assert!(!a.left_race(true));

        // Already full screen in the menus: the race stays full screen and leaving it does too.
        let mut a = AutoFullscreen::default();
        assert!(!a.race_started(true, true, true));
        assert!(!a.left_race(true));
        assert_eq!(a, AutoFullscreen::default());

        // Hidden or headset runs never enter, and a race that left manually is not left again.
        let mut a = AutoFullscreen::default();
        assert!(!a.race_started(true, false, false));
        assert!(a.race_started(true, false, true));
        assert!(!a.left_race(false), "already windowed by hand");
        assert_eq!(a, AutoFullscreen::default());
    }
}
