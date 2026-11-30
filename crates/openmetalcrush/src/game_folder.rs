//! Which Monster Truck Madness 2 folder the game mounts, in one place.
//!
//! In order: `--install` (for testing), the folder Options keeps (Setup, Reload POD.INI), the folder holding the
//! executable when it has a `POD.INI` (OMC copied into the game's root folder), else `$OPENMTM2_GAMES/mtm2`, else
//! ~/games/mtm2 (the development layout).

use crate::cli::Args;
use omc_assets::install::find_case_insensitive;
use omc_rules::mounts::Mounts;
use std::path::{Path, PathBuf};

/// The folder holding the executable, when it is a game folder: it has a `POD.INI`. On macOS an app bundle's folder
/// is looked at too (the executable lies in `<name>.app/Contents/MacOS`).
pub fn exe_folder() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    exe_candidates(exe.parent()?).into_iter().find(|d| is_game_folder(d))
}

/// The folders looked at for a `POD.INI`: the executable's own, then, inside a macOS app bundle
/// (`<name>.app/Contents/MacOS`), the folder holding the `.app`, so the bundle can be dropped into the game's folder
/// as the bare executable is.
fn exe_candidates(dir: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![dir.to_path_buf()];
    if dir.ends_with("Contents/MacOS") {
        let app = dir.parent().and_then(Path::parent);
        if let Some(outside) = app.filter(|a| a.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))).and_then(Path::parent) {
            candidates.push(outside.to_path_buf());
        }
    }
    candidates
}

/// A folder with a `POD.INI` (any case).
pub fn is_game_folder(folder: &Path) -> bool {
    find_case_insensitive(folder, "POD.INI").is_some_and(|p| p.is_file())
}

/// The development layout's folder: `$OPENMTM2_GAMES/mtm2`, else ~/games/mtm2.
pub fn dev_folder() -> PathBuf {
    std::env::var_os("OPENMTM2_GAMES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("games"))
        .join("mtm2")
}

/// `--install`, set once at start (`init`): the process's arguments do not change.
static INSTALL: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// Keep `--install` for every later lookup.
pub fn init(args: &Args) {
    let _ = INSTALL.set(args.install.as_ref().map(PathBuf::from));
}

fn install_arg() -> Option<&'static Path> {
    INSTALL.get().and_then(|i| i.as_deref())
}

/// The folder used when Options keeps none: `--install`, else the executable's folder, else the development one.
pub fn default_folder() -> PathBuf {
    install_arg().map(Path::to_path_buf).unwrap_or_else(|| exe_folder().unwrap_or_else(dev_folder))
}

fn folder_with(install: Option<&Path>, mounts: &Mounts, default: impl FnOnce() -> PathBuf) -> PathBuf {
    match (install, &mounts.folder) {
        (Some(i), _) => i.to_path_buf(),
        (None, Some(f)) => PathBuf::from(f),
        (None, None) => default(),
    }
}

/// The folder the game mounts: `--install`, else Options' folder, else the default.
pub fn game_folder(mounts: &Mounts) -> PathBuf {
    folder_with(install_arg(), mounts, default_folder)
}

/// The folder that is not Options' own: `--install`, or the default when Options keeps none. `None` when Options'
/// folder is the one used.
fn found_folder(mounts: &Mounts) -> Option<PathBuf> {
    (install_arg().is_some() || mounts.folder.is_none()).then(|| game_folder(mounts))
}

/// The mounts as the menus and the POD manager use them: Options' add-ons, order and unmounted archives on the folder
/// `game_folder` names.
pub fn effective_mounts(mounts: &Mounts) -> Mounts {
    let mut m = mounts.clone();
    m.folder = Some(game_folder(mounts).to_string_lossy().into_owned());
    m
}

/// A mount list coming back from the panels (`effective_mounts` changed), as Options stores it: a folder the game
/// found by itself (`--install`, the executable's folder, the development one) is not stored, so it is looked for
/// again at the next start; one the player picked is.
pub fn stored_mounts(m: Mounts, stored: &Mounts) -> Mounts {
    keep_found(m, stored, found_folder(stored).as_deref())
}

fn keep_found(mut m: Mounts, stored: &Mounts, found: Option<&Path>) -> Mounts {
    if let (Some(found), Some(f)) = (found, m.folder.as_deref()) {
        if Path::new(f) == found {
            m.folder.clone_from(&stored.folder);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_wins_then_options_then_the_default() {
        let dflt = || PathBuf::from("/default");
        let mut m = Mounts::default();
        assert_eq!(folder_with(None, &m, dflt), PathBuf::from("/default"));
        assert_eq!(folder_with(Some(Path::new("/t")), &m, dflt), PathBuf::from("/t"));
        m.folder = Some("/kept".into());
        assert_eq!(folder_with(None, &m, dflt), PathBuf::from("/kept"));
        assert_eq!(folder_with(Some(Path::new("/t")), &m, dflt), PathBuf::from("/t"));
    }

    #[test]
    fn a_folder_found_by_itself_is_not_stored() {
        let found = Path::new("/game");
        let mut m = Mounts { folder: Some("/game".into()), ..Default::default() };
        m.unmounted.push("TPARK.POD".into());
        let back = keep_found(m.clone(), &Mounts::default(), Some(found));
        assert_eq!(back.folder, None);
        assert_eq!(back.unmounted, ["TPARK.POD"]);
        // One the player picked (another folder) is stored.
        m.folder = Some("/other".into());
        assert_eq!(keep_found(m.clone(), &Mounts::default(), Some(found)).folder.as_deref(), Some("/other"));
        // Options' own folder in use: kept as it is.
        let kept = Mounts { folder: Some("/game".into()), ..Default::default() };
        m.folder = Some("/game".into());
        assert_eq!(keep_found(m, &kept, None).folder.as_deref(), Some("/game"));
    }

    #[test]
    fn an_app_bundle_looks_beside_the_app() {
        let bundled = exe_candidates(Path::new("/Games/MTM2/OpenMetalCrush.app/Contents/MacOS"));
        assert_eq!(bundled, [PathBuf::from("/Games/MTM2/OpenMetalCrush.app/Contents/MacOS"), PathBuf::from("/Games/MTM2")]);
        assert_eq!(exe_candidates(Path::new("/Games/MTM2")), [PathBuf::from("/Games/MTM2")]);
        assert_eq!(exe_candidates(Path::new("/x/NotABundle/Contents/MacOS")).len(), 1);
    }

    #[test]
    fn a_folder_with_pod_ini_is_a_game_folder() {
        let dir = std::env::temp_dir().join(format!("omc-game-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_game_folder(&dir));
        std::fs::write(dir.join("pod.ini"), "0\r\n").unwrap();
        assert!(is_game_folder(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
