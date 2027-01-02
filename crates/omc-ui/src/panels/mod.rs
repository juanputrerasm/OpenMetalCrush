//! The egui panels: Options (`options`, its Extension Manager `extension_manager`), the POD manager (`pod_manager`), Setup's install folder (`install`), the
//! console (`console`), the jukebox (`jukebox`), the error dialog (`error_dialog`), the FPS counter (`fps_counter`)
//! and the `omc watch` restart button (`restart`). Ported from OpenMTM2 `src/ui/` (each module names its file); the
//! game menus are the bitmap UI's. Kpodman lite (`kpodman_lite`) is OMC's own, a port of KPodman 1.1.1.
//!
//! The panels are egui only: what needs the machine (file dialogs, the archives, the gamepad, the window) is asked of
//! the app through `PanelHost`, and what changes the app (settings put to use, a new mount list, another screen) is
//! handed back as `PanelAction`s from each `show`.

pub mod console;
pub mod error_dialog;
pub mod extension_manager;
pub mod fps_counter;
pub mod install;
pub mod jukebox;
pub mod kpodman_lite;
pub mod options;
pub mod mtm2_browser;
pub mod pod_manager;
pub mod restart;
pub mod widgets;

use omc_rules::extensions::format::InstalledExtension;
use omc_rules::graphics::Hardware;
use omc_rules::mounts::Mounts;
use omc_rules::settings::Settings;
use std::path::{Path, PathBuf};

/// A file type a dialog offers: its name and extensions.
pub type FileFilter<'a> = (&'a str, &'a [&'a str]);

/// One mounted archive as the POD manager lists it (worker/addon-store.js `describeMounts`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PodRow {
    pub key: String,
    pub name: String,
    pub game: Option<String>,
    pub source: String,
    pub format: String,
    pub entries: usize,
    pub tracks: usize,
    pub trucks: usize,
    pub size: Option<u64>,
    pub removable: bool,
    pub install: bool,
    /// Listed but its file does not exist: shown as missing, never mounted.
    pub missing: bool,
}

/// What Setup and Reload POD.INI learn of a Monster Truck Madness 2 folder (install/inspect-source.js `inspectSource`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallCheck {
    pub ok: bool,
    pub message: String,
    /// The POD.INI keys of the archives found, in its order.
    pub keys: Vec<String>,
    pub missing: Vec<String>,
}

/// Another game's folder (`inspectGameFolder`): its label, its archives `(path in the folder, path on disk, game)`,
/// and those listed but missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFolder {
    pub label: String,
    pub files: Vec<(String, String, Option<String>)>,
    pub missing: Vec<String>,
}

/// What the panels ask of the app.
pub trait PanelHost {
    /// What the mounted archives let the game offer.
    fn features(&self) -> omc_rules::mounts::GameFeatures;
    /// The install's `.LOC` files.
    fn loc_files(&self) -> Vec<String>;
    /// Whether the install has the game's videos (they are read in place).
    fn has_videos(&self) -> bool;
    /// The graphics chip, memory and screen, for Auto.
    fn hardware(&self) -> Hardware;
    /// The buttons of the gamepad in use, pressed or not, in the standard order.
    fn pad_buttons(&mut self) -> Vec<bool>;
    /// Every axis of the connected devices, to find a steering wheel's controls by.
    fn wheel_readings(&mut self) -> Vec<omc_rules::input::wheel::WheelReading> {
        Vec::new()
    }
    /// Both motors in turn: "ok", "no gamepad" or "no rumble".
    fn test_rumble(&mut self) -> &'static str;
    fn is_fullscreen(&self) -> bool;
    /// The value a running tournament holds for AI Speed, if one is under way.
    fn tournament_ai_speed(&self) -> Option<f64> {
        None
    }
    /// Ray tracing is off because Direct3D 12 draws without dxcompiler.dll beside the exe (Options' hint).
    fn rt_needs_dxc(&self) -> bool {
        false
    }
    /// A native open dialog; empty when cancelled.
    fn pick_open(&mut self, title: &str, filters: &[FileFilter<'_>], many: bool) -> Vec<PathBuf>;
    /// A native save dialog.
    fn pick_save(&mut self, title: &str, file_name: &str, filters: &[FileFilter<'_>]) -> Option<PathBuf>;
    /// A native folder dialog.
    fn pick_folder(&mut self, title: &str) -> Option<PathBuf>;
    /// Write the settings as an options file.
    fn export_settings(&mut self, settings: &Settings, path: &Path) -> Result<(), String>;
    /// Read an options file (OpenMTM2's or this one's); the mounts stay `current`'s.
    fn import_settings(&mut self, path: &Path, current: &Settings) -> Result<Settings, String>;
    /// Look at a Monster Truck Madness 2 folder.
    fn inspect_install(&mut self, folder: &Path) -> InstallCheck;
    /// Look at another game's folder.
    fn inspect_game_folder(&mut self, folder: &Path) -> Result<GameFolder, String>;
    /// The game of an archive on disk.
    fn file_game(&mut self, path: &Path) -> Option<String>;
    /// The archives `mounts` mounts, in mount order.
    fn pod_rows(&mut self, mounts: &Mounts) -> Vec<PodRow>;
    /// The extensions the archives of `mounts` hold.
    fn extensions(&mut self, _mounts: &Mounts) -> Vec<InstalledExtension> {
        Vec::new()
    }
    /// The trucks of `mounts` a menu shows, .TRK file and name: whose own settings an extension may keep.
    fn trucks(&mut self, _mounts: &Mounts) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The extensions of an archive on disk, before it is added.
    fn inspect_extension_file(&mut self, _path: &Path) -> Result<Vec<InstalledExtension>, String> {
        Ok(Vec::new())
    }
    /// Write an installed extension alone to a POD at `to`, with `settings` as its defaults when given.
    fn export_extension(&mut self, _mounts: &Mounts, _extension: &InstalledExtension, _settings: Option<&serde_json::Value>, _to: &Path) -> Result<(), String> {
        Ok(())
    }
    /// Kpodman lite's disk (`kpodman_lite::KpodmanHost`), where there is one.
    fn kpodman(&mut self) -> Option<&mut dyn kpodman_lite::KpodmanHost> {
        None
    }
    /// Whether an OpenXR runtime or mock VR mode is available.
    fn vr_available(&self) -> bool {
        false
    }
    /// Whether the game is currently presenting in VR.
    fn vr_active(&self) -> bool {
        false
    }
    /// Racing in the headset, the truck file whose seat the Headset tab moves (OpenMTM2's VR Options board,
    /// `src/game/vr/vr-menus.js`, moves the seat of the truck being driven).
    fn vr_seat_truck(&self) -> Option<String> {
        None
    }
    /// Whether the graphics card traces rays (OpenMetalCrush's ray tracing, docs/RAY_TRACING.md): its switches are greyed
    /// out without.
    fn ray_tracing_available(&self) -> bool {
        false
    }
}

/// A screen the Options footer leaves for (after asking about unsaved changes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    WinnersCircle,
    HallOfFame,
    Start,
    About,
}

/// What a panel hands back to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelAction {
    /// Put these settings to use and store them (Save, Import, Setup): the live settings become them.
    Use(Box<Settings>),
    /// Store just the Options window height, leaving the live game settings and their draft alone.
    SetOptionsHeight(u32),
    SetPodHeight(u32),
    /// The mount list changed at once (the POD manager, Add or Reload POD.INI, Setup): store it in the live settings.
    SetMounts(Mounts),
    /// The mounted archives changed: mount again and read the catalogue afresh (ui/pod-refresh.js).
    Remount,
    ToggleFullscreen,
    ToggleVr,
    Go(Screen),
    /// Instant Replay: a replay file to watch.
    Replay(PathBuf),
    /// Load race: a saved race (`*.mtm`) to start where it was left.
    LoadRace(PathBuf),
    /// The jukebox dialog.
    Jukebox,
    /// A button of the jukebox dialog, for the app's jukebox to carry out.
    JukeboxCommand(jukebox::JukeboxCommand),
    /// The POD manager, opened from Options.
    PodManager,
    /// Kpodman lite, opened from the POD manager.
    KpodmanLite,
    /// The game's `player.pro` and `MTM2 High Scores` to add to the drivers and the Hall of Fame.
    ImportGameSaves(Vec<PathBuf>),
    /// Write the drivers and the Hall of Fame as the game's two files into this folder.
    ExportGameSaves(PathBuf),
    /// Start the app again (the error dialog's Reload).
    Restart,
    /// A panel closed.
    Closed,
}

/// A size in megabytes as the POD manager shows it.
pub fn megabytes(bytes: Option<u64>) -> String {
    bytes.map(|b| format!("{:.1} MB", b as f64 / 1_048_576.0)).unwrap_or_default()
}

/// One egui pass in a test, its textures dropped (they belong to no renderer).
#[cfg(test)]
pub(crate) fn test_pass(ctx: &egui::Context, mut f: impl FnMut(&egui::Context)) {
    let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| f(ctx));
    out.textures_delta.clear();
}
