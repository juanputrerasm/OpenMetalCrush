//! Kpodman lite's disk (`omc_ui::panels::kpodman_lite::KpodmanHost` on the panels' `DesktopHost`): the game folder's
//! `pod.ini` read and written (the old one kept as `pod.ini.bak` first), the PODs found and what they hold
//! (`omc_assets::kpodman_lite`, cached by file size and time), and the preferences with the saved lists in
//! `kpodman-lite.json` in OMC's settings folder (`storage::config_dir`). On the first run KPodman's own
//! `preferences.json` is imported when there is one (KPodman 1.1.1 `Preferences/PreferencesStore.cs` `ResolvePath`:
//! `%APPDATA%\KPodman` on Windows, `~/Library/Application Support/KPodman` on macOS). OMC's own feature
//! (docs/PARITY.md).

use crate::panels::DesktopHost;
use omc_assets::install::find_case_insensitive;
use omc_rules::kpodman_lite::{parse_preferences, preferences_json, PodContents, Preferences, PREFERENCES_FILE};
use omc_ui::panels::kpodman_lite::KpodmanHost;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

/// An archive's size, time and contents, by its path.
type Cache = Mutex<HashMap<PathBuf, (u64, Option<SystemTime>, PodContents)>>;

/// What each archive held when last read, by its path, size and time: the windows read every POD again on each
/// Refresh, and the files rarely change.
fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn contents(path: &Path) -> Option<PodContents> {
    let meta = std::fs::metadata(path).ok()?;
    let stamp = (meta.len(), meta.modified().ok());
    if let Some((len, time, c)) = cache().lock().ok()?.get(path) {
        if (*len, *time) == stamp {
            return Some(c.clone());
        }
    }
    let c = omc_assets::kpodman_lite::pod_contents(path)?;
    if let Ok(mut m) = cache().lock() {
        m.insert(path.to_path_buf(), (stamp.0, stamp.1, c.clone()));
    }
    Some(c)
}

/// The folder's `pod.ini`, any case, by the name it has on disk (so a save keeps that name).
fn pod_ini_path(root: &Path) -> Option<PathBuf> {
    let named = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("pod.ini")) && p.is_file());
    named.or_else(|| find_case_insensitive(root, "POD.INI").filter(|p| p.is_file()))
}

/// The folder's `pod.ini` as text (any case), if it has one (the POD manager's mtm2.com installs append to it).
pub fn read_pod_ini_text(root: &Path) -> Option<String> {
    std::fs::read(pod_ini_path(root)?).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Save: the folder's `pod.ini` copied to `<its name>.bak`, then `text` written in its place (through a temporary
/// file, so a failed write leaves the old one). Returns the backup made, if there was a file to keep.
pub fn save_pod_ini(root: &Path, text: &str) -> io::Result<Option<PathBuf>> {
    let target = pod_ini_path(root).unwrap_or_else(|| root.join("pod.ini"));
    let backup = if target.is_file() {
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "pod.ini".into());
        let bak = target.with_file_name(format!("{name}.bak"));
        std::fs::copy(&target, &bak)?;
        Some(bak)
    } else {
        None
    };
    let tmp = target.with_file_name("pod.ini.kpodman-lite.tmp");
    std::fs::write(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, &target)?;
    Ok(backup)
}

/// Where KPodman keeps its preferences on this machine, if it would keep them anywhere.
fn kpodman_preferences() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| home.map(|h| h.join("AppData").join("Roaming"))).map(|d| d.join("KPodman").join("preferences.json"))
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library").join("Application Support").join("KPodman").join("preferences.json"))
    } else {
        None
    }
}

/// The preferences in `dir`, else KPodman's from `kpodman` (then stored in `dir`), else the defaults.
pub fn load_preferences(dir: &Path, kpodman: Option<&Path>) -> (Preferences, Option<String>) {
    let own = dir.join(PREFERENCES_FILE);
    if let Ok(text) = std::fs::read_to_string(&own) {
        return (parse_preferences(&text), None);
    }
    let Some(theirs) = kpodman.filter(|p| p.is_file()) else { return (Preferences::default(), None) };
    let Ok(text) = std::fs::read_to_string(theirs) else { return (Preferences::default(), None) };
    let prefs = parse_preferences(&text);
    // The import is a convenience: a failure to keep it does not stop the window.
    let _ = save_preferences(dir, &prefs);
    (prefs, Some(theirs.display().to_string()))
}

pub fn save_preferences(dir: &Path, prefs: &Preferences) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(PREFERENCES_FILE);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, preferences_json(prefs))?;
    std::fs::rename(&tmp, &path)
}

impl KpodmanHost for DesktopHost<'_> {
    fn kl_read_pod_ini(&mut self, root: &Path) -> Result<Option<String>, String> {
        match pod_ini_path(root) {
            Some(p) => std::fs::read(&p).map(|b| Some(String::from_utf8_lossy(&b).into_owned())).map_err(|e| format!("{}: {e}", p.display())),
            None => Ok(None),
        }
    }
    fn kl_save_pod_ini(&mut self, root: &Path, text: &str) -> Result<Option<PathBuf>, String> {
        save_pod_ini(root, text).map_err(|e| format!("{}: {e}", root.display()))
    }
    fn kl_discover(&mut self, root: &Path, prefs: &Preferences, mounted: &[String]) -> Vec<String> {
        omc_assets::kpodman_lite::discover(root, &prefs.extra_pod_folders, prefs.folder_depth, mounted)
    }
    fn kl_contents(&mut self, root: &Path, entry: &str) -> Option<PodContents> {
        contents(&omc_assets::kpodman_lite::resolve(root, entry)?)
    }
    fn kl_exists(&self, root: &Path, entry: &str) -> bool {
        omc_assets::kpodman_lite::resolve(root, entry).is_some()
    }
    fn kl_root_files(&mut self, root: &Path) -> Vec<String> {
        omc_assets::kpodman_lite::root_files(root)
    }
    fn kl_load_preferences(&mut self) -> (Preferences, Option<String>) {
        load_preferences(&crate::storage::config_dir(), kpodman_preferences().as_deref())
    }
    fn kl_save_preferences(&mut self, prefs: &Preferences) -> Result<(), String> {
        save_preferences(&crate::storage::config_dir(), prefs).map_err(|e| e.to_string())
    }
    fn kl_read_text(&mut self, path: &Path) -> Result<String, String> {
        std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{}: {e}", path.display()))
    }
    fn kl_write_text(&mut self, path: &Path, text: &str) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }
    fn kl_absolute(&mut self, folder: &Path) -> String {
        std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf()).to_string_lossy().into_owned()
    }
    fn kl_now(&self) -> String {
        crate::storage::iso_now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_assets::addons::{inspect_install, mount_all};
    use omc_rules::kpodman_lite::{pod_ini_text, read_pod_ini};
    use omc_rules::mounts::{Mounts, REQUIRED_PODS};
    use openphotex::pod::{write_pod1, Pod1Entry};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omc-kpodman-lite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pod(path: &Path, file: &str) {
        pod_of(path, &[file]);
    }

    fn pod_of(path: &Path, files: &[&str]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let list: Vec<Pod1Entry> = files.iter().map(|f| Pod1Entry { name: f, data: b"data", palette_name: None }).collect();
        let bytes = write_pod1("kpodman lite test", &list).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// A game folder in a temporary directory (never the player's): the required archives, one in a subfolder with a
    /// space, one in an extra folder outside. Discovery by depth, Save keeping the old file then writing the new one,
    /// and the mounts read again in the new order, the outside archive by its absolute path.
    #[test]
    fn save_keeps_a_backup_and_the_reload_sees_the_new_order() {
        let dir = scratch("save");
        let root = dir.join("game");
        // The files the game needs, by content (`REQUIRED_ROLES`), in the first archive; the others hold other files.
        let needed: Vec<String> = omc_rules::mounts::REQUIRED_ROLES.iter().flat_map(|(_, f)| f.iter().map(|p| p.replace(".*", ".WAV").replace('*', "X").replace('/', "\\"))).collect();
        let needed: Vec<&str> = needed.iter().map(String::as_str).collect();
        for (i, name) in REQUIRED_PODS.iter().enumerate() {
            if i == 0 {
                pod_of(&root.join(name), &needed);
            } else {
                pod(&root.join(name), &format!("F{i}.TXT"));
            }
        }
        pod(&root.join("My Pods").join("TRACK ONE.POD"), "WORLD\\ONE.SIT");
        pod(&root.join("My Pods").join("deep").join("TWO.POD"), "WORLD\\TWO.SIT");
        let extra = dir.join("extra pods");
        pod(&extra.join("OUTSIDE.POD"), "TRUCK\\OUT.TRK");
        let old = pod_ini_text(&REQUIRED_PODS);
        std::fs::write(root.join("pod.ini"), &old).unwrap();

        let prefs = Preferences { extra_pod_folders: vec![extra.to_string_lossy().into_owned()], folder_depth: 1, ..Default::default() };
        let mounted = read_pod_ini(&old);
        let found = omc_assets::kpodman_lite::discover(&root, &prefs.extra_pod_folders, prefs.folder_depth, &mounted);
        assert_eq!(found[0], "My Pods/TRACK ONE.POD", "{found:?}");
        assert!(!found.iter().any(|f| f.ends_with("TWO.POD")), "depth 1 leaves the deeper folder out: {found:?}");
        let outside = found.iter().find(|f| f.ends_with("OUTSIDE.POD")).unwrap().clone();
        assert!(Path::new(&outside).is_absolute());

        // The new order: the outside archive and the one with spaces first, the required ones after.
        let mut entries = vec![outside.clone(), "My Pods/TRACK ONE.POD".to_string()];
        entries.extend(REQUIRED_PODS.iter().rev().map(|s| s.to_string()));
        let text = pod_ini_text(&entries);
        let backup = save_pod_ini(&root, &text).unwrap().expect("a backup");
        assert_eq!(backup.file_name().unwrap(), "pod.ini.bak");
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), old);
        let written = std::fs::read(root.join("pod.ini")).unwrap();
        assert_eq!(written, text.as_bytes());
        assert!(!written.starts_with(&[0xef, 0xbb, 0xbf]) && text.contains("\r\n"));

        // Reload POD.INI's reading: every archive found, in the new order.
        let check = inspect_install(&root);
        assert!(check.ok, "{}", check.message);
        assert!(check.missing.is_empty(), "{:?}", check.missing);
        assert_eq!(check.files.len(), entries.len());
        assert_eq!(check.files[0].1, PathBuf::from(&outside));
        // Either separator: Windows joins the folder with a backslash.
        assert!(check.files[1].1.to_string_lossy().to_uppercase().replace('\\', "/").ends_with("MY PODS/TRACK ONE.POD"));
        let mut mounts = Mounts { folder: Some(root.to_string_lossy().into_owned()), unmounted: vec!["UI.POD".into()], ..Default::default() };
        let back = mounts.reload_pod_ini(&check.files.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>());
        assert_eq!(back, ["UI.POD"]);
        let all = mount_all(&mounts);
        assert_eq!(all.infos.len(), entries.len(), "{:?}", all.warnings);
        assert_eq!(all.infos[0].path, PathBuf::from(&outside));
        assert_eq!(all.infos.last().unwrap().name, "STARTUP.POD");

        // A second save keeps the first new file as the backup.
        save_pod_ini(&root, &pod_ini_text(&REQUIRED_PODS)).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("pod.ini.bak")).unwrap(), text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preferences_are_imported_from_kpodman_once() {
        let dir = scratch("prefs");
        let theirs = dir.join("KPodman").join("preferences.json");
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        std::fs::write(&theirs, r#"{"podLimit": 99, "folderDepth": 3, "savedPodLists": []}"#).unwrap();
        let ours = dir.join("omc");
        let (p, from) = load_preferences(&ours, Some(&theirs));
        assert_eq!(p.folder_depth, 3);
        assert!(from.is_some());
        assert!(ours.join(PREFERENCES_FILE).is_file());
        let (again, from) = load_preferences(&ours, Some(&theirs));
        assert_eq!(again, p);
        assert!(from.is_none());
        let (none, _) = load_preferences(&dir.join("empty"), None);
        assert_eq!(none, Preferences::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
