//! Where the player's settings and the error logs are kept: the platform's config folder, the desktop's counterpart of
//! the browser's `localStorage` in OpenMTM2 `src/app/settings.js` (`loadSettings`, `saveSettings`, `hasSavedSettings`;
//! its `clearSettings` serves only the browser's Clear game data, not ported) and of Options' Export and Import
//! settings (a file the player picks).
//!
//! - macOS: `~/Library/Application Support/<name>`
//! - Windows: `%APPDATA%\<name>`
//! - elsewhere: `$XDG_CONFIG_HOME/<name>`, else `~/.config/<name>`
//!
//! with `<name>` the product's (`product::NAME`). `OMC_CONFIG_DIR` points it elsewhere (tests, a portable copy).
//! Only settings and logs are written; the game's archives are never copied (docs/PARITY.md).

use crate::product;
use omc_rules::settings::{options_file, read_options_file, Settings};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The settings file's name in the folder.
const SETTINGS_FILE: &str = "settings.json";

/// The platform's config folder for the product.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OMC_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let base = if cfg!(target_os = "macos") {
        home().join("Library").join("Application Support")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home)
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
    };
    base.join(product::NAME)
}

/// The settings and logs in one folder.
#[derive(Debug, Clone)]
pub struct Storage {
    dir: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Storage::new()
    }
}

impl Storage {
    /// The platform's folder.
    pub fn new() -> Storage {
        Storage { dir: config_dir() }
    }

    /// Another folder.
    #[cfg(test)]
    pub fn at(dir: impl Into<PathBuf>) -> Storage {
        Storage { dir: dir.into() }
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn settings_path(&self) -> PathBuf {
        self.dir.join(SETTINGS_FILE)
    }

    /// The folder error reports are written to.
    pub fn log_dir(&self) -> PathBuf {
        self.dir.join("logs")
    }

    /// The user folder where external PBR material layer packs live (`<config>/materials/`).
    pub fn materials_dir(&self) -> PathBuf {
        self.dir.join("materials")
    }

    /// Discovers active external PBR material layer packs from `<config>/materials/`, beside the executable,
    /// beside the game install (if any), and any explicit CLI pack folders.
    pub fn load_material_packs(
        &self,
        settings: &Settings,
        extra_dirs: &[PathBuf],
        install: Option<&Path>,
    ) -> omc_assets::materials::MaterialPackSet {
        let mut roots = vec![self.materials_dir()];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("materials"));
            }
        }
        if let Some(inst) = install {
            roots.push(inst.join("materials"));
        }
        let set = omc_assets::materials::MaterialPackSet::discover(&roots, extra_dirs, &settings.pbr_packs, settings.pbr_auto_maps);
        for w in &set.warnings {
            eprintln!("materials: {w}");
        }
        set
    }

    /// The settings (`loadSettings`): the stored ones brought up to this version, or the defaults when there are none
    /// or they cannot be read.
    pub fn load_settings(&self) -> Settings {
        match std::fs::read_to_string(self.settings_path()) {
            Ok(text) => Settings::from_json(&text),
            Err(_) => Settings::default(),
        }
    }

    /// Store the settings (`saveSettings`), written whole beside the old file and moved over it, so a crash never
    /// leaves half a file.
    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        write_atomic(&self.settings_path(), settings.to_json().as_bytes())
    }

    /// Whether settings were ever saved here (a first start has none; `hasSavedSettings`).
    pub fn has_saved_settings(&self) -> bool {
        self.settings_path().is_file()
    }

    /// Write the settings as an options file (Options, Data: Export settings), readable by OpenMTM2's Import too.
    pub fn export_options(&self, settings: &Settings, path: &Path) -> io::Result<()> {
        write_atomic(path, options_file(settings, &iso_now()).as_bytes())
    }

    /// The settings of an options file, OpenMTM2's or this one's, any version up to this one (Import settings). The
    /// install folder, add-ons and Options dialog height stay those of `current`: they belong to this machine.
    pub fn import_options(path: &Path, current: &Settings) -> Result<Settings, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut settings = read_options_file(&text)?;
        settings.mounts = current.mounts.clone();
        settings.options_window_height = current.options_window_height;
        settings.pod_window_height = current.pod_window_height;
        Ok(settings)
    }

    /// Write an error report to the log folder; returns its path.
    pub fn write_log(&self, text: &str) -> io::Result<PathBuf> {
        let dir = self.log_dir();
        std::fs::create_dir_all(&dir)?;
        let stamp = iso_now().replace([':', '.'], "-");
        let path = dir.join(format!("error-{stamp}.txt"));
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

/// The platform's cache folder for the product (Options' Saved shader cache): the config folder's `cache` under
/// `OMC_CONFIG_DIR`, else the system's caches.
pub fn cache_dir() -> PathBuf {
    if std::env::var_os("OMC_CONFIG_DIR").is_some() {
        return config_dir().join("cache");
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let base = if cfg!(target_os = "macos") {
        home().join("Library").join("Caches")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA")).map(PathBuf::from).unwrap_or_else(home)
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"))
    };
    base.join(product::NAME)
}

fn pipeline_cache_path(key: &str) -> PathBuf {
    let name: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    cache_dir().join(format!("{name}.bin"))
}

/// Options' Saved shader cache, read as the renderer opens (`omc_render::pipeline_cache::CacheLoad`).
pub fn load_pipeline_cache(key: &str) -> Option<Vec<u8>> {
    std::fs::read(pipeline_cache_path(key)).ok()
}

/// Saves the renderer's shader cache when one is open and it has grown since the last save (a track's new pipelines).
pub fn save_pipeline_cache() {
    static SAVED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let Some((key, bytes)) = omc_render::pipeline_cache::data() else { return };
    if bytes.len() == SAVED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    match write_atomic(&pipeline_cache_path(&key), &bytes) {
        Ok(()) => SAVED.store(bytes.len(), std::sync::atomic::Ordering::Relaxed),
        Err(e) => eprintln!("shader cache: {e}"),
    }
}

/// Write `bytes` to `path` through a temporary file beside it.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Now as ISO 8601 in UTC, as JavaScript's `toISOString`.
pub fn iso_now() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    iso_of(d.as_secs() as i64, d.subsec_millis())
}

/// Seconds since 1970 as ISO 8601 (the civil date from the day count, Howard Hinnant's algorithm).
fn iso_of(secs: i64, millis: u32) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::settings::Look;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omc-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn settings_round_trip_through_the_folder() {
        let store = Storage::at(scratch("round"));
        assert!(!store.has_saved_settings());
        assert_eq!(store.load_settings(), Settings::default());
        let mut s = Settings { look: Look::Classic, laps: 7, options_window_height: 930, ..Default::default() };
        s.mounts.folder = Some("/games/mtm2".into());
        store.save_settings(&s).unwrap();
        assert!(store.has_saved_settings());
        assert_eq!(store.load_settings(), s);
        std::fs::write(store.settings_path(), "{ broken").unwrap();
        assert_eq!(store.load_settings(), Settings::default());
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn an_export_reads_back_and_keeps_this_machines_mounts() {
        let store = Storage::at(scratch("export"));
        let s = Settings { laps: 9, ..Default::default() };
        let file = store.dir().join("openmtm2-settings.json");
        store.export_options(&s, &file).unwrap();
        let mut here = Settings::default();
        here.mounts.folder = Some("/here".into());
        here.options_window_height = 940;
        let back = Storage::import_options(&file, &here).unwrap();
        assert_eq!(back.laps, 9);
        assert_eq!(back.options_window_height, 940);
        assert_eq!(back.mounts.folder.as_deref(), Some("/here"));
        // An OpenMTM2 export, as its Options (Data) writes it.
        std::fs::write(&file, r#"{"format":"openmtm2-options","version":15,"exported":"2026-11-01T00:00:00.000Z","settings":{"look":"classic","touchControls":"on"}}"#).unwrap();
        let js = Storage::import_options(&file, &here).unwrap();
        assert_eq!(js.look, Look::Classic);
        assert_eq!(js.extra["touchControls"], "on");
        let _ = std::fs::remove_dir_all(store.dir());
    }

    #[test]
    fn times_read_as_javascript_writes_them() {
        assert_eq!(iso_of(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_of(1_760_400_000, 5), "2025-10-14T00:00:00.005Z");
        assert_eq!(iso_of(951_782_400, 0), "2000-02-29T00:00:00.000Z");
    }
}
