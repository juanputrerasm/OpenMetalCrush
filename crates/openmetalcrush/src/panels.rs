//! The egui panels in the window: Options, the POD manager, Setup, the error dialog and the FPS counter
//! (`omc_ui::panels`), with what they ask of the machine (`PanelHost`: native file dialogs through rfd, the archives
//! through `omc_assets::addons`, the gamepad, the window) and the error reporting OpenMTM2's `ui/error-dialog.js`
//! `startErrorReporting` sets up: here a panic hook that writes a log file to the config folder and shows the report
//! in the dialog on the next frame, or in a native message box when the window can no longer draw.
//!
//! The app hooks it in three places: `on_window_event` for every window event (true: the panels took it, the game
//! does not see it), `frame` once a frame before the renderer's `render` (it runs the egui pass that the renderer then
//! draws over the HUD), and `PanelAction`s back for the screens (another screen, a replay, a remount).

use crate::pads::Pads;
use crate::product;
use crate::storage::Storage;
use omc_assets::addons::{file_game, inspect_game_folder, inspect_install, mount_all};
use omc_render::{Hud, Renderer};
use omc_assets::extension_store;
use omc_rules::extensions::format::{manifest_with_defaults, ExtensionPod, InstalledExtension};
use omc_rules::graphics::Hardware;
use omc_rules::mounts::{GameFeatures, Mounts};
use omc_rules::settings::Settings;
use omc_rules::strings::{Strings, StringsStore};
use omc_ui::panels::console::{register_settings_commands, Console, ConsoleSettings};
use omc_ui::panels::error_dialog::{ErrorDialog, ErrorInput, ErrorKind};
use omc_ui::panels::fps_counter::FpsCounter;
use omc_ui::panels::install::InstallPanel;
use omc_ui::panels::options::OptionsPanel;
use omc_ui::panels::kpodman_lite::{KpodmanHost, KpodmanLite};
use omc_ui::panels::pod_manager::PodManager;
use omc_ui::panels::{FileFilter, GameFolder, InstallCheck, PanelAction, PanelHost, PodRow};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use winit::event::{ElementState, WindowEvent};
use winit::keyboard::PhysicalKey;
use winit::window::{Fullscreen, Window};

/// What the mounted archives and the install hold that the menus and Options go by: what they let the game offer
/// (`GameFeatures`), the `.LOC` files, whether there are videos.
#[derive(Debug, Clone, Default)]
pub struct InstallInfo {
    pub features: GameFeatures,
    pub loc_files: Vec<String>,
    pub has_videos: bool,
}

impl InstallInfo {
    /// Read from the mounts: the install folder's VIDEOS folder, the archives' own files.
    pub fn of(mounts: &Mounts) -> InstallInfo {
        InstallInfo::of_install(mounts.folder.as_deref().map(Path::new), &mount_all(mounts).pods)
    }

    /// Read from the game the menus mounted (`screens::install_folder`, the default folder too, and its archives).
    pub fn of_install(folder: Option<&Path>, pods: &omc_assets::pod_set::PodSet) -> InstallInfo {
        let features = GameFeatures::of(|path| pods.find(path).is_some());
        let has_videos = folder
            .and_then(|f| omc_assets::install::find_case_insensitive(f, "VIDEOS"))
            .and_then(|v| std::fs::read_dir(v).ok())
            .is_some_and(|mut d| d.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().eq_ignore_ascii_case("EXTRAS.INI"))));
        let loc_files = pods.list(&[".LOC"]).iter().map(|h| h.path.clone()).collect();
        InstallInfo { features, loc_files, has_videos }
    }
}

/// The machine side of the panels (Kpodman lite's disk too: `crate::kpodman_lite`).
pub(crate) struct DesktopHost<'a> {
    window: &'a Window,
    pads: &'a mut Pads,
    storage: &'a Storage,
    info: &'a InstallInfo,
    adapter: &'a str,
    rt_needs_dxc: bool,
    vr_available: bool,
    vr_active: bool,
    /// The truck whose seat the headset sits in, racing in the headset (`UiPanels::vr_seat_truck`).
    vr_seat: Option<&'a str>,
    /// The renderer traces rays (`Renderer::traces_rays`).
    ray_tracing: bool,
}

fn dialog(title: &str, filters: &[FileFilter<'_>]) -> rfd::FileDialog {
    let mut d = rfd::FileDialog::new().set_title(title);
    for (name, exts) in filters {
        d = d.add_filter(*name, exts);
    }
    d
}

/// What the graphics preset's Auto reads of this machine (OpenMTM2 src/app/graphics-hardware.js `graphicsHardware`):
/// the chip's name from wgpu's adapter, and the points a full screen is drawn at, at most two pixels a point. The
/// memory figure is a browser's (`navigator.deviceMemory`) and is not read.
/// Microsoft's dxcompiler.dll sits beside the exe, where wgpu loads it for Direct3D 12 (its Dx12Compiler::Auto).
fn dxc_beside_exe() -> bool {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("dxcompiler.dll").is_file())).unwrap_or(false)
}

pub fn graphics_hardware(window: &Window, adapter: &str) -> Hardware {
    let ratio = window.scale_factor().max(1e-3);
    let pixels = match window.current_monitor() {
        Some(m) => {
            let s = m.size();
            (s.width as f64 / ratio) * (s.height as f64 / ratio) * ratio.min(2.0).powi(2)
        }
        None => {
            let s = window.inner_size();
            s.width as f64 * s.height as f64
        }
    };
    Hardware { renderer: adapter.to_string(), device_memory: None, pixels: Some(pixels) }
}

impl PanelHost for DesktopHost<'_> {
    fn features(&self) -> GameFeatures {
        self.info.features
    }
    fn loc_files(&self) -> Vec<String> {
        self.info.loc_files.clone()
    }
    fn has_videos(&self) -> bool {
        self.info.has_videos
    }
    fn rt_needs_dxc(&self) -> bool {
        self.rt_needs_dxc
    }
    fn hardware(&self) -> Hardware {
        graphics_hardware(self.window, self.adapter)
    }
    fn pad_buttons(&mut self) -> Vec<bool> {
        self.pads.update();
        self.pads.pad().map(|p| p.binding_buttons()).unwrap_or_default()
    }
    fn wheel_readings(&mut self) -> Vec<omc_rules::input::wheel::WheelReading> {
        self.pads.update();
        self.pads.wheel_readings()
    }
    fn test_rumble(&mut self) -> &'static str {
        self.pads.test_rumble()
    }
    fn is_fullscreen(&self) -> bool {
        self.window.fullscreen().is_some()
    }
    fn pick_open(&mut self, title: &str, filters: &[FileFilter<'_>], many: bool) -> Vec<PathBuf> {
        let d = dialog(title, filters);
        if many {
            d.pick_files().unwrap_or_default()
        } else {
            d.pick_file().into_iter().collect()
        }
    }
    fn pick_save(&mut self, title: &str, file_name: &str, filters: &[FileFilter<'_>]) -> Option<PathBuf> {
        dialog(title, filters).set_file_name(file_name).save_file()
    }
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }
    fn export_settings(&mut self, settings: &Settings, path: &Path) -> Result<(), String> {
        self.storage.export_options(settings, path).map_err(|e| format!("{}: {e}", path.display()))
    }
    fn import_settings(&mut self, path: &Path, current: &Settings) -> Result<Settings, String> {
        Storage::import_options(path, current)
    }
    fn inspect_install(&mut self, folder: &Path) -> InstallCheck {
        let f = inspect_install(folder);
        InstallCheck { ok: f.ok, message: f.message, keys: f.files.into_iter().map(|(k, _)| k).collect(), missing: f.missing }
    }
    fn inspect_game_folder(&mut self, folder: &Path) -> Result<GameFolder, String> {
        let (label, files, missing) = inspect_game_folder(folder)?;
        let files = files.into_iter().map(|(name, path)| { let game = file_game(&path); (name, path.to_string_lossy().into_owned(), game) }).collect();
        Ok(GameFolder { label, files, missing })
    }
    fn file_game(&mut self, path: &Path) -> Option<String> {
        file_game(path)
    }
    fn pod_rows(&mut self, mounts: &Mounts) -> Vec<PodRow> {
        let mounted = mount_all(mounts);
        mounted
            .infos
            .into_iter()
            .chain(mounted.missing)
            .map(|i| PodRow {
                key: i.key,
                name: i.name,
                game: i.game,
                source: i.source,
                format: i.format,
                entries: i.entries,
                tracks: i.tracks,
                trucks: i.trucks,
                size: i.size,
                removable: i.removable,
                install: i.install,
                missing: i.missing,
            })
            .collect()
    }
    fn extensions(&mut self, mounts: &Mounts) -> Vec<InstalledExtension> {
        let mounted = mount_all(&crate::game_folder::effective_mounts(mounts));
        extension_store::installed_extensions(mounted.pods.all_mounts().zip(&mounted.infos).map(|(m, i)| {
            // One of the install's is the POD manager's to unmount.
            (m, ExtensionPod { key: i.key.clone(), name: i.name.clone(), removable: i.removable && !i.install })
        }))
    }
    fn trucks(&mut self, mounts: &Mounts) -> Vec<(String, String)> {
        let mounted = mount_all(&crate::game_folder::effective_mounts(mounts));
        omc_assets::catalog::build_catalog(&mounted.pods).trucks.into_iter().filter(|t| !t.hidden).map(|t| (t.file, t.name)).collect()
    }
    fn inspect_extension_file(&mut self, path: &Path) -> Result<Vec<InstalledExtension>, String> {
        extension_store::inspect_extension_file(path)
    }
    fn export_extension(&mut self, mounts: &Mounts, extension: &InstalledExtension, settings: Option<&serde_json::Value>, to: &Path) -> Result<(), String> {
        let mounted = mount_all(&crate::game_folder::effective_mounts(mounts));
        let from = mounted.pods.all_mounts().zip(&mounted.infos).find(|(_, i)| i.key == extension.pod.key).map(|(m, _)| m);
        let (Some(from), Some(manifest)) = (from, &extension.manifest) else { return Err(format!("{} is not mounted.", extension.pod.name)) };
        let with = |source: &str| settings.and_then(|s| manifest_with_defaults(source, &manifest.settings, Some(s)));
        let bytes = extension_store::export_extension(from, &extension.folder, manifest, with)?;
        std::fs::write(to, bytes).map_err(|e| format!("{}: {e}", to.display()))
    }
    fn kpodman(&mut self) -> Option<&mut dyn KpodmanHost> {
        Some(self)
    }
    fn vr_available(&self) -> bool {
        self.vr_available
    }
    fn ray_tracing_available(&self) -> bool {
        self.ray_tracing
    }
    fn vr_active(&self) -> bool {
        self.vr_active
    }
    fn vr_seat_truck(&self) -> Option<String> {
        self.vr_seat.map(str::to_owned)
    }
}

/// The panels and their egui input.
pub struct UiPanels {
    state: egui_winit::State,
    storage: Storage,
    /// The message table in force (the language and `.LOC` loaded by the app).
    pub strings: Arc<Strings>,
    pub info: InstallInfo,
    pub options: OptionsPanel,
    pub pods: PodManager,
    /// Kpodman lite, opened from the POD manager (OMC's own).
    pub kpodman: KpodmanLite,
    pub install: InstallPanel,
    pub errors: ErrorDialog,
    pub fps: FpsCounter,
    /// Set by a race for its frame's pass: the FPS counter is a race's (ui/fps-counter.js, made by race.js and
    /// replay.js only), so the menus never show it.
    pub race_frame: bool,
    /// The jukebox dialog; the app sets its `view` while it is open (`crate::menu_sound`).
    pub jukebox: omc_ui::panels::jukebox::JukeboxPanel,
    /// Direct3D 12 without ray queries and no dxcompiler.dll beside the exe: Options says to bring it.
    rt_needs_dxc: bool,
    /// Whether VR (OpenXR or mock) is available for the Options Headset tab button.
    pub vr_available: bool,
    /// Racing in the headset, the truck file whose seat Options' Headset tab moves (set by the race each frame).
    pub vr_seat_truck: Option<String>,
    /// Whether the renderer traces rays, for Options' ray tracing switches.
    ray_tracing: bool,
    /// Where the headset's laser last met the menus' pane, egui points (`laser`).
    laser_at: Option<egui::Pos2>,
    /// The laser's trigger is down on the panels: egui has its press and is owed the release.
    laser_down: bool,
    /// The panels were last drawn larger for the headset (`frame`).
    zoomed: bool,
}

impl UiPanels {
    /// Over the renderer's egui context (the HUD's), for this window.
    pub fn new(window: &Window, renderer: &Renderer, storage: Storage, settings: &Settings, strings: Arc<Strings>) -> UiPanels {
        let ctx = renderer.egui_context().clone();
        let state = egui_winit::State::new(ctx, egui::ViewportId::ROOT, window, Some(window.scale_factor() as f32), window.theme(), None);
        UiPanels {
            state,
            storage,
            strings,
            info: InstallInfo::of(&crate::game_folder::effective_mounts(&settings.mounts)),
            options: OptionsPanel::new(),
            // The mtm2.com tab's downloads (`pod_downloads`), their files in OMC's settings folder.
            pods: PodManager::new().with_mtm2(Box::new(crate::pod_downloads::PodDownloads::start(crate::storage::config_dir()))),
            kpodman: KpodmanLite::new(),
            install: InstallPanel::new(),
            errors: ErrorDialog::new(),
            fps: FpsCounter::new(settings.fps_counter),
            race_frame: false,
            jukebox: omc_ui::panels::jukebox::JukeboxPanel::new(),
            rt_needs_dxc: renderer.is_dx12() && !renderer.traces_rays() && !dxc_beside_exe(),
            vr_available: false,
            vr_seat_truck: None,
            ray_tracing: renderer.traces_rays(),
            laser_at: None,
            laser_down: false,
            zoomed: false,
        }
    }

    /// A panel that takes the whole of the input is up: the game leaves the keys and the mouse alone.
    pub fn blocks_game_input(&self) -> bool {
        self.options.is_open() || self.pods.is_open() || self.kpodman.is_open() || self.install.is_open() || self.errors.is_open() || self.jukebox.is_open()
    }

    /// Whether the gamepad is Options' (a button being bound): the menus leave it alone.
    #[allow(dead_code)] // for the menu screens, which open the panels
    pub fn pad_captured(&self) -> bool {
        self.options.pad_captured()
    }

    /// A window event. True when the panels took it.
    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent, modifiers: winit::keyboard::ModifiersState) -> bool {
        // While a key is being bound, every key is Options' and egui does not see it.
        if self.options.capturing_keys() {
            if let WindowEvent::KeyboardInput { event: key, .. } = event {
                if key.state == ElementState::Pressed && !key.repeat {
                    if let PhysicalKey::Code(code) = key.physical_key {
                        self.options.capture_key_with_shift(&crate::app::key_code_name(code), modifiers.shift_key());
                    }
                }
                return true;
            }
        }
        let r = self.state.on_window_event(window, event);
        // egui-winit reports Tab as consumed always (for its focus change), so the race never saw it: Tab is a Map key
        // (bindings.js `map: ["Tab", "KeyM"]`). egui keeps it while a text field has the keys (the chat box's Tab to
        // the team, ui/race-chat.js) or a panel blocks the game.
        let tab = matches!(event, WindowEvent::KeyboardInput { event: key, .. } if key.physical_key == PhysicalKey::Code(winit::keyboard::KeyCode::Tab));
        let consumed = egui_takes(r.consumed, tab, self.state.egui_ctx().egui_wants_keyboard_input());
        consumed || (self.blocks_game_input() && matches!(event, WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }))
    }

    /// The headset's laser on the menus' pane, as the mouse (OMC's own, `crate::vr_pane`): where it meets the pane in the
    /// window's pixels, its trigger going down (`Some(true)`) or up, and wheel lines (down positive). The window's own
    /// mouse is not the panels' meanwhile (`Panels::on_window_event`).
    pub fn laser(&mut self, window: &Window, at: Option<[f32; 2]>, button: Option<bool>, wheel: f32) {
        let ppp = egui_winit::pixels_per_point(self.state.egui_ctx(), window);
        let events = &mut self.state.egui_input_mut().events;
        let modifiers = egui::Modifiers::default();
        match at.map(|[x, y]| egui::pos2(x / ppp, y / ppp)) {
            Some(pos) => {
                events.push(egui::Event::PointerMoved(pos));
                self.laser_at = Some(pos);
            }
            // Off the pane the pointer is gone, but not while its trigger is down: egui drags on, as with the mouse
            // off the window, and gets the release where the laser last was.
            None if self.laser_at.is_some() && button.is_none() && !self.laser_down => {
                events.push(egui::Event::PointerGone);
                self.laser_at = None;
            }
            None => {}
        }
        if let (Some(pressed), Some(pos)) = (button, self.laser_at) {
            events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers });
            self.laser_down = pressed;
            if !pressed && at.is_none() {
                events.push(egui::Event::PointerGone);
                self.laser_at = None;
            }
        }
        if wheel != 0.0 {
            events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -wheel), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers });
        }
    }

    /// The laser leaves the panels (the pane went down, the headset came on or off, the race handed over): a trigger
    /// still down on them is let go where it was, and the pointer is gone.
    pub fn laser_gone(&mut self) {
        let events = &mut self.state.egui_input_mut().events;
        if let Some(pos) = self.laser_at.take() {
            if std::mem::take(&mut self.laser_down) {
                events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::default() });
            }
            events.push(egui::Event::PointerGone);
        }
        self.laser_down = false;
    }

    /// Open Options (`openOptionsModal`).
    #[allow(dead_code)] // for the menu screens, which open the panels
    /// `in_race`: from a race's pause menu (`OptionsPanel::in_race`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_options(&mut self, window: &Window, pads: &mut Pads, adapter: &str, settings: &Settings, tab: Option<&str>, extension: Option<&str>, in_race: bool) {
        let mut host = DesktopHost { window, pads, storage: &self.storage, info: &self.info, adapter, rt_needs_dxc: self.rt_needs_dxc, vr_available: self.vr_available, vr_active: false, vr_seat: self.vr_seat_truck.as_deref(), ray_tracing: self.ray_tracing };
        self.options.open(settings, &mut host, tab, extension);
        self.options.in_race = in_race;
    }

    /// A panel by its `--panel` name (a dev check): the POD manager, or Kpodman lite and one of its windows.
    pub fn open_named(&mut self, window: &Window, pads: &mut Pads, adapter: &str, settings: &Settings, name: &str) {
        let mut host = DesktopHost { window, pads, storage: &self.storage, info: &self.info, adapter, rt_needs_dxc: self.rt_needs_dxc, vr_available: self.vr_available, vr_active: false, vr_seat: self.vr_seat_truck.as_deref(), ray_tracing: self.ray_tracing };
        let mounts = crate::game_folder::effective_mounts(&settings.mounts);
        let (panel, view) = name.split_once(':').unwrap_or((name, ""));
        match panel {
            "pod-manager" => self.pods.open_at_height(settings.pod_window_height, &mounts, &mut host),
            "kpodman-lite" => {
                self.kpodman.open(&mounts, &self.strings, &mut host);
                self.kpodman.open_view(view, &mut host);
            }
            "extensions" => self.options.open(settings, &mut host, Some("Extensions"), Some(view).filter(|v| !v.is_empty())),
            _ => eprintln!("--panel: no panel {name}"),
        }
    }

    /// Open Setup (the install screen).
    #[allow(dead_code)] // for the menu screens, which open the panels
    pub fn open_install(&mut self, settings: &Settings, problem: Option<String>) {
        let first = !self.storage.has_saved_settings();
        let languages: Vec<String> = std::env::var("LANG").ok().into_iter().collect();
        self.install.open(settings, first, &languages, problem);
    }

    /// One frame's egui pass: the error reports that came in, every panel, then `extra` (the race's console, the
    /// screens' own egui). Settings put to use are stored and made live in `settings`; the rest comes back.
    pub fn frame(
        &mut self, window: &Window, renderer: &mut Renderer, pads: &mut Pads, hud: &Hud, settings: &mut Settings, mut extra: impl FnMut(&egui::Context),
    ) -> Vec<PanelAction> {
        for e in take_reports() {
            let rows = debug_rows(settings, renderer, window);
            self.errors.report(e, product::NAME, &local_stamp(), &rows);
        }
        // In the headset the panels hang on the pane: drawn larger, to read there as on the monitor (`vr_pane::pane_zoom`).
        // Back on the desktop they are drawn at 1 once, and egui's own zoom keys work there as they did.
        let headset = renderer.xr_active();
        let zoom = if headset { Some(crate::vr_pane::pane_zoom(window.inner_size().height, window.scale_factor())) } else { self.zoomed.then_some(1.0) };
        if let Some(zoom) = zoom.filter(|z| (self.state.egui_ctx().zoom_factor() - z).abs() > 1e-3) {
            self.state.egui_ctx().set_zoom_factor(zoom);
        }
        self.zoomed = headset;
        let input = self.state.take_egui_input(window);
        let adapter = renderer.adapter_name().to_string();
        let mut actions = Vec::new();
        let live = settings.clone();
        let race_frame = std::mem::take(&mut self.race_frame);
        // Files dropped on the menus go to the POD manager (`installPodDrop`): not in a race, not on Setup.
        let dropped: Vec<PathBuf> = if race_frame || self.install.is_open() { Vec::new() } else { input.dropped_files.iter().map(|f| f.path().to_path_buf()).collect() };
        let platform = {
            let kpodman = &mut self.kpodman;
            let (options, pods, install, errors, fps, strings, jukebox) = (&mut self.options, &mut self.pods, &mut self.install, &mut self.errors, &mut self.fps, &self.strings, &mut self.jukebox);
            let vr_available = self.vr_available;
            let vr_active = renderer.xr_active();
            let mut host = DesktopHost { window, pads, storage: &self.storage, info: &self.info, adapter: &adapter, rt_needs_dxc: self.rt_needs_dxc, vr_available, vr_active, vr_seat: self.vr_seat_truck.as_deref(), ray_tracing: self.ray_tracing };
            renderer.run_ui(input, hud, |ctx| {
                actions.extend(install.show(ctx, strings, product::NAME, &mut host));
                actions.extend(options.show(ctx, strings, &mut host));
                if let Some(i) = actions.iter().position(|a| *a == PanelAction::PodManager) {
                    actions.remove(i);
                    // The folder the menus mounted, the one Options keeps or the one found (`game_folder`).
                    pods.open_at_height(live.pod_window_height, &crate::game_folder::effective_mounts(&live.mounts), &mut host);
                }
                if !dropped.is_empty() {
                    pods.add_dropped(&dropped, &crate::game_folder::effective_mounts(&live.mounts), strings, &mut host);
                }
                actions.extend(pods.show(ctx, strings, &mut host));
                // Kpodman lite, from the POD manager's button, on the folder it listed; when it closes the POD manager
                // opens again, on the mounts as they then are.
                if let Some(i) = actions.iter().position(|a| *a == PanelAction::KpodmanLite) {
                    actions.remove(i);
                    kpodman.open(&latest_mounts(&actions, &live), strings, &mut host);
                }
                actions.extend(kpodman.show(ctx, strings, &mut host));
                if let Some(i) = actions.iter().position(|a| *a == PanelAction::PodManager) {
                    actions.remove(i);
                    pods.open_at_height(live.pod_window_height, &latest_mounts(&actions, &live), &mut host);
                }
                // Options' Jukebox button (ui/jukebox-dialog.js `openJukebox`), over Options.
                if let Some(i) = actions.iter().position(|a| *a == PanelAction::Jukebox) {
                    actions.remove(i);
                    jukebox.open();
                }
                actions.extend(jukebox.show(ctx, strings));
                if race_frame {
                    fps.show(ctx, None, &[]);
                }
                extra(ctx);
                actions.extend(errors.show(ctx, strings, product::NAME));
            })
        };
        self.state.handle_platform_output(window, platform);
        let mut rest = Vec::new();
        for a in actions {
            match a {
                PanelAction::Use(s) => {
                    *settings = *s;
                    if self.fps.visible() != settings.fps_counter {
                        self.fps.set_visible(settings.fps_counter);
                    }
                    self.save(settings);
                    rest.push(PanelAction::Use(Box::new(settings.clone())));
                }
                PanelAction::SetPodHeight(height) => {
                    settings.pod_window_height = height;
                    self.options.pod_height_changed(height);
                    self.save(settings);
                }
                PanelAction::SetOptionsHeight(height) => {
                    settings.options_window_height = height;
                    self.save(settings);
                }
                PanelAction::SetMounts(m) => {
                    settings.mounts = crate::game_folder::stored_mounts(m, &settings.mounts);
                    self.options.mounts_changed(&settings.mounts);
                    self.save(settings);
                }
                PanelAction::Remount => {
                    self.info = InstallInfo::of(&crate::game_folder::effective_mounts(&settings.mounts));
                    rest.push(PanelAction::Remount);
                }
                PanelAction::ToggleFullscreen => {
                    window.set_fullscreen(if window.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) });
                }
                PanelAction::Restart => restart(),
                other => rest.push(other),
            }
        }
        rest
    }

    fn save(&mut self, settings: &Settings) {
        if let Err(e) = self.storage.save_settings(settings) {
            // Not stored: the session keeps working with what it has, as OpenMTM2 does when storage is refused.
            eprintln!("{}: {}: {e}", product::NAME, self.storage.settings_path().display());
        }
    }
}

/// The mounts the panels work on: the last list a panel handed back this frame (not yet stored), else the live one.
fn latest_mounts(actions: &[PanelAction], live: &Settings) -> Mounts {
    actions
        .iter()
        .rev()
        .find_map(|a| if let PanelAction::SetMounts(m) = a { Some(m.clone()) } else { None })
        .unwrap_or_else(|| crate::game_folder::effective_mounts(&live.mounts))
}

/// What the console's settings commands act on: a copy of the live settings, taken back when a command stored them.
#[derive(Default)]
pub struct ConsoleCx {
    pub settings: Settings,
    pub saved: bool,
    pub music_before: Option<f64>,
}

impl ConsoleSettings for ConsoleCx {
    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }
    fn save(&mut self) {
        self.saved = true;
    }
    fn music_before(&mut self) -> &mut Option<f64> {
        &mut self.music_before
    }
}

/// The settings and every egui panel, as the app holds them: the one field the app keeps for Phase 4's shell.
pub struct Shell {
    /// The live settings (`context.settings`): every screen reads them; a panel's Save replaces them and stores them.
    pub settings: Settings,
    pub storage: Storage,
    /// Made with the window (`attach`).
    pub ui: Option<UiPanels>,
    /// The race's console (`ui/console.js`), with the settings commands; the race screen registers its own.
    pub console: Console<ConsoleCx>,
    console_cx: ConsoleCx,
    /// Text for the clipboard, put there on the next egui pass (the invite link, multiplayer.js `clipboard.writeText`).
    pub copy: Option<String>,
    /// The message table in force (`context.t`), made again when the language or the wording changes.
    strings: StringsStore,
}

impl Shell {
    /// The stored settings (`loadSettings`).
    pub fn load() -> Shell {
        let storage = Storage::new();
        let settings = storage.load_settings();
        let mut console = Console::new(Vec::new(), Some(format!("{}\nType help for commands", product::watermark())));
        register_settings_commands(&mut console);
        let mut shell = Shell { settings, storage, ui: None, console, console_cx: ConsoleCx::default(), copy: None, strings: StringsStore::new() };
        shell.sync_strings();
        shell
    }

    /// The message table again when the settings' language or `.LOC` wording changed (options-panel.js `use`:
    /// `loadStrings`), so every screen, panel and the HUD read it from the next frame. True when it changed.
    pub fn sync_strings(&mut self) -> bool {
        let preferred: Vec<String> = std::env::var("LANG").ok().into_iter().collect();
        let language = omc_rules::settings::language_of(&self.settings, &preferred);
        let settings = &self.settings;
        let changed = self.strings.sync(language, &settings.wording, |path| wording_messages(settings, path));
        if let Some(ui) = self.ui.as_mut() {
            ui.strings = self.strings.current();
        }
        changed
    }

    /// The message table in use.
    pub fn strings(&self) -> Arc<Strings> {
        self.strings.current()
    }

    /// How many tables were made: a screen or view made with an older one is made again (the screen under Options
    /// redrawn, options-panel.js `redraw`).
    pub fn strings_generation(&self) -> u64 {
        self.strings.generation()
    }

    /// The window and its GPU are up: the game has started, and Auto picks the graphics preset for this machine
    /// (OpenMTM2 src/app/main.js `applyGraphics` after `loadSettings`).
    pub fn attach(&mut self, window: &Window, renderer: &Renderer) {
        omc_rules::graphics::apply_graphics(&mut self.settings, &graphics_hardware(window, renderer.adapter_name()));
        self.sync_strings();
        self.ui = Some(UiPanels::new(window, renderer, self.storage.clone(), &self.settings, self.strings.current()));
    }

    /// Whether the panels (egui) take the pointer where it is: a press there is not the menus'.
    pub fn wants_pointer(&self) -> bool {
        self.ui.as_ref().is_some_and(|u| u.state.egui_ctx().egui_wants_pointer_input() || u.state.egui_ctx().is_pointer_over_egui())
    }

    /// The headset's laser on the menus' pane, as the mouse (`UiPanels::laser`).
    pub fn laser(&mut self, window: &Window, at: Option<[f32; 2]>, button: Option<bool>, wheel: f32) {
        if let Some(ui) = self.ui.as_mut() {
            ui.laser(window, at, button, wheel);
        }
    }

    /// The laser leaves the panels (`UiPanels::laser_gone`).
    pub fn laser_gone(&mut self) {
        if let Some(ui) = self.ui.as_mut() {
            ui.laser_gone();
        }
    }

    /// A window event; true when the panels or the console took it and the game must not see it.
    pub fn on_window_event(&mut self, window: &Window, event: &WindowEvent, modifiers: winit::keyboard::ModifiersState) -> bool {
        if let WindowEvent::KeyboardInput { event: key, .. } = event {
            let capturing = self.ui.as_ref().is_some_and(|u| u.options.capturing_keys());
            if !capturing && key.state == ElementState::Pressed && !key.repeat {
                if let PhysicalKey::Code(code) = key.physical_key {
                    if self.console.on_key(&crate::app::key_code_name(code), modifiers.control_key(), modifiers.alt_key(), modifiers.super_key()) {
                        return true;
                    }
                }
            }
        }
        let taken = self.ui.as_mut().is_some_and(|u| u.on_window_event(window, event, modifiers));
        // While the console is open its keys do not reach the game.
        taken || (self.console.is_open() && matches!(event, WindowEvent::KeyboardInput { .. }))
    }

    /// Whether the game should leave the input alone this frame.
    #[allow(dead_code)] // for the menu screens, which open the panels
    pub fn blocks_game_input(&self) -> bool {
        self.console.is_open() || self.ui.as_ref().is_some_and(UiPanels::blocks_game_input)
    }

    /// One frame's panels, before `renderer.render` (which draws them over `hud`). What the screens must do comes back.
    pub fn frame(&mut self, window: &Window, renderer: &mut Renderer, pads: &mut Pads, hud: &Hud) -> Vec<PanelAction> {
        self.frame_with(window, renderer, pads, hud, |_| {})
    }

    /// `frame` with the race's own egui over the HUD and under the panels (the pause menu, GOLD's prompt).
    pub fn frame_with(&mut self, window: &Window, renderer: &mut Renderer, pads: &mut Pads, hud: &Hud, mut race: impl FnMut(&egui::Context)) -> Vec<PanelAction> {
        let Some(ui) = self.ui.as_mut() else { return Vec::new() };
        let (console, cx) = (&mut self.console, &mut self.console_cx);
        if console.is_open() {
            cx.settings.clone_from(&self.settings);
            cx.saved = false;
        }
        let strings = Arc::clone(&ui.strings);
        let copy = self.copy.take();
        let actions = ui.frame(window, renderer, pads, hud, &mut self.settings, |ctx| {
            if let Some(text) = &copy {
                ctx.copy_text(text.clone());
            }
            race(ctx);
            console.show(ctx, &strings, cx);
        });
        if self.console_cx.saved {
            self.console_cx.saved = false;
            self.settings.clone_from(&self.console_cx.settings);
            ui.fps.set_visible(self.settings.fps_counter);
            if let Err(e) = self.storage.save_settings(&self.settings) {
                eprintln!("{}: {e}", product::NAME);
            }
        }
        // A language or wording put to use (Options, Setup, the console) is in force from the next frame; new
        // archives may hold another `.LOC`.
        if actions.contains(&PanelAction::Remount) {
            self.strings.invalidate();
        }
        self.sync_strings();
        actions
    }
}

/// Whether egui keeps a window event from the game: what it reported consumed, except Tab when no text field has the
/// keys (egui-winit reports every Tab consumed, for its focus change).
fn egui_takes(consumed: bool, tab: bool, wants_keyboard: bool) -> bool {
    consumed && !(tab && !wants_keyboard)
}

/// The messages of the `.LOC` at `path` in the settings' archives (`context.assets.call("loc")`); none when it cannot
/// be read, and the standard wording stays.
fn wording_messages(settings: &Settings, path: &str) -> Vec<(String, String)> {
    let mounted = mount_all(&crate::game_folder::effective_mounts(&settings.mounts));
    let bytes = mounted.pods.read(path).ok().flatten().unwrap_or_default();
    openphotex::mtm::loc::parse_loc(&bytes).unwrap_or_default().into_iter().map(|m| (m.tag, m.text)).collect()
}

/// What the report says the game knew (`addDebugInfo("app", ...)`).
fn debug_rows(settings: &Settings, renderer: &Renderer, window: &Window) -> Vec<(String, String)> {
    let size = window.inner_size();
    vec![
        ("Version".into(), product::watermark().to_string()),
        ("Graphics".into(), settings.graphics.to_string()),
        ("GPU".into(), renderer.adapter()),
        ("Backend".into(), renderer.backend()),
        ("Window".into(), format!("{}x{} at {}x", size.width, size.height, window.scale_factor())),
        ("System".into(), format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)),
    ]
}

/// Start the app again with the same arguments (the error dialog's Reload).
fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn();
    }
    std::process::exit(0);
}

/// Reports from the panic hook, for the dialog's next frame.
fn reports() -> &'static Mutex<Vec<ErrorInput>> {
    static REPORTS: OnceLock<Mutex<Vec<ErrorInput>>> = OnceLock::new();
    REPORTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn take_reports() -> Vec<ErrorInput> {
    reports().lock().map(|mut r| std::mem::take(&mut *r)).unwrap_or_default()
}

/// Report a failure that is not a panic (a lost device, a stalled simulation) to the dialog.
pub fn report_error(input: ErrorInput) {
    if let Ok(mut r) = reports().lock() {
        r.push(input);
    }
}

/// The panic hook (`window.addEventListener("error")`): the report is written to `logs/` in the config folder and
/// printed; a panic on another thread (the simulation's, an asset worker's) is shown in the dialog on the next frame,
/// as fatal; one on the main thread, which takes the window with it, in a native message box, unless the run is
/// `hidden` (a test or a measurement, which never shows anything).
pub fn install_panic_hook(storage: Storage, hidden: bool) {
    let storage = Arc::new(storage);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic with no message".into());
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed").to_string();
        let main = name == "main";
        let stack: Vec<String> = std::backtrace::Backtrace::force_capture().to_string().lines().map(String::from).collect();
        let input = ErrorInput {
            message: message.clone(),
            where_: location.clone().unwrap_or_default(),
            fatal: true,
            kind: if name.contains("sim") { ErrorKind::Stalled } else { ErrorKind::Other },
            thread: (!main).then(|| name.clone()),
            location,
            stack,
        };
        let text = omc_ui::panels::error_dialog::format_report(&input, product::NAME, &local_stamp(), 1, &[("Version".into(), product::watermark())]);
        let log = storage.write_log(&text).ok();
        if main {
            if !hidden {
                let (title, hint) = omc_ui::panels::error_dialog::explain(&input, product::NAME);
                let mut body = format!("{title}\n\n{hint}\n\n{message}");
                if let Some(p) = &log {
                    body.push_str(&format!("\n\nThe report is in {}", p.display()));
                }
                let _ = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(format!("{} error", product::NAME)).set_description(body).show();
            }
        } else {
            report_error(input);
        }
        if let Some(p) = &log {
            eprintln!("{}: the error report is in {}", product::NAME, p.display());
        }
        default(info);
    }));
}

/// The local time as "YYYY-MM-DD HH:MM:SS" (the report's stamp).
fn local_stamp() -> String {
    #[cfg(unix)]
    {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let t = secs as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: `localtime_r` writes only into `tm`, which lives for the call.
        if !unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
            return format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec);
        }
    }
    let iso = crate::storage::iso_now();
    format!("{} {} UTC", &iso[..10], &iso[11..19])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_info_reads_nothing_without_a_folder() {
        let info = InstallInfo::of(&Mounts::default());
        assert!(info.features == GameFeatures::default() && info.loc_files.is_empty() && !info.has_videos);
    }

    #[test]
    fn tab_reaches_the_race_unless_a_text_field_has_the_keys() {
        // Tab is a Map key (bindings.js); in the chat box's field it turns the box to the team (ui/race-chat.js).
        assert!(!egui_takes(true, true, false));
        assert!(egui_takes(true, true, true));
        // Other keys as egui said.
        assert!(egui_takes(true, false, false));
        assert!(!egui_takes(false, false, false));
    }

    #[test]
    fn reports_wait_for_the_next_frame() {
        report_error(ErrorInput { message: "device lost".into(), where_: String::new(), fatal: true, kind: ErrorKind::DeviceLost, thread: None, location: None, stack: Vec::new() });
        let got = take_reports();
        assert_eq!(got.len(), 1);
        assert!(take_reports().is_empty());
        assert!(local_stamp().len() >= 19);
    }
}
