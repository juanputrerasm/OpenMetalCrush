//! What the desktop mounts: the install folder and the add-on archives, as paths, with the mount order the POD manager
//! sets. The bookkeeping of OpenMTM2 `src/worker/addon-store.js` (its manifest: `archives`, `order`, `next`; `addPods`,
//! `addGameFolder`, `removePod`, `setMountOrder`, `reloadPodIni`, `orderMounts`) and the `unmounted` list of
//! `src/worker/install-store.js`, on paths instead of copies: nothing is copied, an archive is read where it lies.
//!
//! Pure; the archives are opened by `omc-assets` (`addons`). Required archives (`install/required-pods.js`) stay.

use serde::{Deserialize, Serialize};

crate::choice_enum! {
    /// Where an add-on came from: picked by hand, or with a game folder's `POD.INI`.
    pub enum AddonSource { Manual = "manual", Folder = "folder" }
}

/// One added archive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Addon {
    /// The mount key: `m<n>:<NAME>` by hand, `f<n>:<path in the folder>` from a folder.
    pub key: String,
    /// The archive's name, upper case.
    pub name: String,
    /// Where it is on disk.
    pub path: String,
    pub source: AddonSource,
    /// The folder's label (its name) for a folder's archives, "" by hand.
    pub label: String,
    /// The game it was read as ("MTM2", "EVO1"...), once known.
    pub game: Option<String>,
}

/// The install and the add-ons.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Mounts {
    /// The Monster Truck Madness 2 folder (the one holding `POD.INI`), mounted in place.
    pub folder: Option<String>,
    pub addons: Vec<Addon>,
    /// Every mount key, first mounted first; mounts it does not list keep their place after the listed ones.
    pub order: Vec<String>,
    /// The install's archives taken out until Reload POD.INI, by their POD.INI key.
    pub unmounted: Vec<String>,
    /// The next slot number for a key.
    pub next: u32,
}

/// The retail game's archives, by name: what a new POD.INI lists first (Kpodman lite) and nothing more. Whether a set
/// of archives can run the game is told by what they hold (`REQUIRED_ROLES`), never by their names: the files may be
/// in any archive, under any name, or all merged into one.
pub const REQUIRED_PODS: [&str; 6] = ["STARTUP.POD", "MUSIC.POD", "SOUND.POD", "COCKPIT.POD", "TRUCK2.POD", "UI.POD"];
/// The trial's names for the retail archives (`TRIAL_POD_NAMES`): said to the player as such (the trial is found).
pub const TRIAL_POD_NAMES: [(&str, &str); 4] = [("MUSICX.POD", "MUSIC.POD"), ("SOUNDX.POD", "SOUND.POD"), ("TRUCK2X.POD", "TRUCK2.POD"), ("UIX.POD", "UI.POD")];

/// What the game cannot run without, each by the files that stand for it: `(role, files)`, every file needed, found
/// in whichever mounted archive holds it. A path is written as the archive's normalised names are (upper case, `/`);
/// `*` stands for any file name in that folder, and an extension `.*` for any sound format the game plays (WAV, OGG,
/// MP3). The files are ones the retail archives, the trial's and OpenMTM2's free pack all hold. Music, the cockpits and
/// the classic menus' art (UI) are not required: the game runs without them (`GameFeatures`).
pub const REQUIRED_ROLES: [(&str, &[&str]); 3] =
    [("Startup", &["DATA/SUN.TXT", "MODELS/GARAGE.BIN"]), ("Sound", &["SOUND/ACCEL3B.*"]), ("Trucks", &["TRUCK/*.TRK", "MODELS/AXLE3.BIN"])];

/// The 1998 menus' screens. The trial, the full game and its official patches have them all; the Community Patches'
/// UI.POD does not (theirs are START480.BMP and so on), nor does the free pack.
pub const CLASSIC_UI_FILES: [&str; 6] = ["UI/START.BMP", "UI/DRIVER.BMP", "UI/RACES.BMP", "UI/GARAGE.BMP", "UI/RESULTS.BMP", "UI/HALLFAME.BMP"];
/// Community Patch 4's default 3D cockpit, its layout and its cab. The free pack has one too.
pub const COCKPIT_3D_FILES: [&str; 2] = ["DATA/_DEFAULT_CP.CPT", "MODELS/_DEFAULT_CP.BIN"];

/// What the mounted archives let the game offer (OpenMTM2 src/install/game-content.js `gameFeatures`), told by the
/// files they hold and by nothing else: not by an archive's name, nor by which MONSTER.EXE lies beside them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GameFeatures {
    /// The classic menus' art is there.
    pub classic_ui: bool,
    /// A 3D cockpit is there.
    pub cockpit3d: bool,
}

impl GameFeatures {
    /// By `has`: whether a file (upper case, `/`) is in some mounted archive.
    pub fn of(has: impl Fn(&str) -> bool) -> GameFeatures {
        GameFeatures { classic_ui: CLASSIC_UI_FILES.iter().all(|f| has(f)), cockpit3d: COCKPIT_3D_FILES.iter().all(|f| has(f)) }
    }

    /// Whether the menus are the classic ones (`resolveSkin`): only where their art is mounted, and then unless the
    /// player chose Modern.
    pub fn classic_menus(&self, choice: crate::settings::Skin) -> bool {
        self.classic_ui && choice != crate::settings::Skin::Modern
    }
}

/// The sound formats a `.*` pattern stands for (`SOUND_EXTENSIONS`).
const SOUND_FORMATS: [&str; 3] = ["WAV", "OGG", "MP3"];

/// Whether an archive name (normalised: upper case, `/`) is the pattern's.
fn matches_pattern(pattern: &str, name: &str) -> bool {
    let (folder, file) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    let (name_folder, name_file) = name.rsplit_once('/').unwrap_or(("", name));
    if folder != name_folder {
        return false;
    }
    if let Some(stem) = file.strip_suffix(".*") {
        return name_file.rsplit_once('.').is_some_and(|(s, ext)| s == stem && SOUND_FORMATS.contains(&ext));
    }
    if let Some(ext) = file.strip_prefix('*') {
        return name_file.len() > ext.len() && name_file.ends_with(ext);
    }
    file == name_file
}

/// A name as the archives normalise theirs: upper case, `/` between folders.
pub fn normal_entry_name(name: &str) -> String {
    name.replace('\\', "/").trim_start_matches('/').to_uppercase()
}

/// The required roles `names` (every mounted archive's entries, normalised) do not meet.
pub fn missing_roles<S: AsRef<str>>(names: &[S]) -> Vec<&'static str> {
    REQUIRED_ROLES.iter().filter(|(_, files)| !files.iter().all(|p| names.iter().any(|n| matches_pattern(p, n.as_ref())))).map(|(role, _)| *role).collect()
}

/// Whether a name (normalised) is one of the files a required role stands on.
pub fn is_required_file(name: &str) -> bool {
    REQUIRED_ROLES.iter().any(|(_, files)| files.iter().any(|p| matches_pattern(p, name)))
}

/// The roles one archive's `names` hold files of, wholly or in part: taking it out may leave them unmet.
pub fn roles_held<S: AsRef<str>>(names: &[S]) -> Vec<&'static str> {
    REQUIRED_ROLES.iter().filter(|(_, files)| files.iter().any(|p| names.iter().any(|n| matches_pattern(p, n.as_ref())))).map(|(role, _)| *role).collect()
}

/// Which of `archives` (each archive's entry names) cannot be taken out: without it a role the whole set meets would
/// go unmet.
pub fn needed_archives<S: AsRef<str>>(archives: &[Vec<S>]) -> Vec<bool> {
    let all: Vec<&str> = archives.iter().flatten().map(|n| n.as_ref()).collect();
    let met: Vec<&str> = REQUIRED_ROLES.iter().map(|(r, _)| *r).filter(|r| !missing_roles(&all).contains(r)).collect();
    (0..archives.len())
        .map(|i| {
            let rest: Vec<&str> = archives.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, a)| a.iter().map(|n| n.as_ref())).collect();
            let lost = missing_roles(&rest);
            met.iter().any(|r| lost.contains(r))
        })
        .collect()
}

/// What the player is told when the archives lack some roles (`requiredPodsMessage`, by content).
pub fn required_roles_message(missing: &[&str]) -> String {
    let files = |role: &str| REQUIRED_ROLES.iter().find(|(r, _)| *r == role).map(|(_, f)| f.join(", ")).unwrap_or_default();
    let lacking: Vec<String> = missing.iter().map(|r| format!("{r} ({})", files(r))).collect();
    format!("The archives POD.INI lists lack files the game needs to run: {}. Pick a folder whose POD.INI lists archives holding them.", lacking.join("; "))
}

/// The file name of an install path, upper case (`podFileName`).
pub fn pod_file_name(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_uppercase().rsplit('/').next().unwrap_or("").to_string()
}

/// The mount key of one of the install's archives.
pub fn install_key(pod_ini_key: &str) -> String {
    format!("install:{pod_ini_key}")
}

/// What adding archives did (`addPods`' answer).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Added {
    pub added: Vec<String>,
    /// Names added by hand before, read again in their old place.
    pub replaced: Vec<String>,
}

impl Mounts {
    /// Archives picked by hand, `(name, path, game)`: one added by hand before under the same name is replaced and keeps
    /// its place in the order (`addPods`).
    pub fn add_pods(&mut self, files: &[(String, String, Option<String>)]) -> Added {
        let mut out = Added::default();
        for (name, path, game) in files {
            let name = name.to_uppercase();
            let before = self.addons.iter().position(|a| a.source == AddonSource::Manual && a.name == name).map(|i| self.addons.remove(i));
            let key = format!("m{}:{name}", self.next);
            self.next += 1;
            if let Some(old) = before {
                for k in self.order.iter_mut() {
                    if *k == old.key {
                        *k = key.clone();
                    }
                }
                out.replaced.push(name.clone());
            }
            self.addons.push(Addon { key, name: name.clone(), path: path.clone(), source: AddonSource::Manual, label: String::new(), game: game.clone() });
            out.added.push(name);
        }
        out
    }

    /// A game folder's archives in its `POD.INI` order, `(path in the folder, path on disk, game)`. A folder added
    /// before under the same label is replaced; archives with no game of their own take the folder's
    /// (`addGameFolder`). Returns the names added and the folder's game.
    pub fn add_game_folder(&mut self, label: &str, files: &[(String, String, Option<String>)]) -> (Vec<String>, Option<String>) {
        let gone: Vec<String> = self.addons.iter().filter(|a| a.source == AddonSource::Folder && a.label == label).map(|a| a.key.clone()).collect();
        self.addons.retain(|a| !(a.source == AddonSource::Folder && a.label == label));
        self.order.retain(|k| !gone.contains(k));
        let slot = format!("f{}", self.next);
        self.next += 1;
        let game = files.iter().find_map(|(_, _, g)| g.clone());
        let mut names = Vec::new();
        for (name, path, own) in files {
            self.addons.push(Addon {
                key: format!("{slot}:{name}"),
                name: name.clone(),
                path: path.clone(),
                source: AddonSource::Folder,
                label: label.to_string(),
                game: own.clone().or_else(|| game.clone()),
            });
            names.push(name.clone());
        }
        (names, game)
    }

    /// Take a mount out by its key (`removePod`): an add-on is forgotten (its file is left where it is), one of the
    /// install's is unmounted until Reload POD.INI. A required archive stays.
    pub fn remove(&mut self, key: &str) -> Result<(), String> {
        if let Some(name) = key.strip_prefix("install:") {
            // Whether the game still runs without it is told by what it holds (`needed_archives`): the POD manager
            // offers Remove only where it does.
            if !self.unmounted.iter().any(|n| n == name) {
                self.unmounted.push(name.to_string());
            }
            return Ok(());
        }
        let Some(i) = self.addons.iter().position(|a| a.key == key) else {
            return Err("Only archives added to the install can be removed here.".into());
        };
        self.addons.remove(i);
        self.order.retain(|k| k != key);
        Ok(())
    }

    /// Store the mount order: every key, first mounted first (`setMountOrder`).
    pub fn set_order(&mut self, keys: Vec<String>) {
        self.order = keys;
    }

    /// Reload POD.INI (`reloadPodIni`): the install's archives all mounted again, first and in the file's order (its
    /// keys); the add-ons keep their order after them. Returns the archives that came back.
    pub fn reload_pod_ini(&mut self, install_keys: &[String]) -> Vec<String> {
        let restored = std::mem::take(&mut self.unmounted);
        let mut order: Vec<String> = install_keys.iter().map(|k| install_key(k)).collect();
        order.extend(self.order.iter().filter(|k| !k.starts_with("install:")).cloned());
        self.order = order;
        restored
    }

    /// Forget everything about the install folder: a new one is picked (Setup).
    pub fn set_folder(&mut self, folder: Option<String>) {
        if self.folder != folder {
            self.unmounted.clear();
            self.order.retain(|k| !k.starts_with("install:"));
        }
        self.folder = folder;
    }
}

/// `keys` (each mount's key, in mount order before the player's order) rearranged by `order` (`orderMounts`): listed
/// keys first in their order, the others after them in their own order. Returns indices into `keys`.
pub fn order_mounts<S: AsRef<str>>(keys: &[S], order: &[String]) -> Vec<usize> {
    let rank = |k: &str| order.iter().position(|o| o == k).unwrap_or(usize::MAX);
    let mut idx: Vec<usize> = (0..keys.len()).collect();
    idx.sort_by_key(|&i| (rank(keys[i].as_ref()), i));
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pod_added_again_keeps_its_place() {
        let mut m = Mounts::default();
        let a = m.add_pods(&[("tpark.pod".into(), "/a/TPARK.POD".into(), Some("MTM2".into()))]);
        assert_eq!(a.added, ["TPARK.POD"]);
        m.set_order(vec!["install:STARTUP.POD".into(), "m0:TPARK.POD".into()]);
        let b = m.add_pods(&[("TPARK.POD".into(), "/b/TPARK.POD".into(), None)]);
        assert_eq!(b.replaced, ["TPARK.POD"]);
        assert_eq!(m.addons.len(), 1);
        assert_eq!(m.addons[0].path, "/b/TPARK.POD");
        assert_eq!(m.order, ["install:STARTUP.POD", "m1:TPARK.POD"]);
    }

    #[test]
    fn a_folder_replaces_its_earlier_self_and_lends_its_game() {
        let mut m = Mounts::default();
        m.add_game_folder("Evo2", &[("ART.POD".into(), "/e/ART.POD".into(), None), ("QUARRY.POD".into(), "/e/QUARRY.POD".into(), Some("EVO2".into()))]);
        assert!(m.addons.iter().all(|a| a.game.as_deref() == Some("EVO2")));
        m.add_game_folder("Evo2", &[("ART.POD".into(), "/e/ART.POD".into(), None)]);
        assert_eq!(m.addons.len(), 1);
        assert_eq!(m.addons[0].key, "f1:ART.POD");
    }

    #[test]
    fn required_archives_stay_and_reload_brings_the_others_back() {
        let mut m = Mounts::default();
        m.remove("install:TPARK.POD").unwrap();
        assert_eq!(m.unmounted, ["TPARK.POD"]);
        m.add_pods(&[("X.POD".into(), "/x".into(), None)]);
        m.set_order(vec!["m0:X.POD".into(), "install:UI.POD".into()]);
        let back = m.reload_pod_ini(&["UI.POD".into(), "TPARK.POD".into()]);
        assert_eq!(back, ["TPARK.POD"]);
        assert_eq!(m.order, ["install:UI.POD", "install:TPARK.POD", "m0:X.POD"]);
        assert!(m.remove("m0:X.POD").is_ok());
        assert!(m.remove("m9:Y.POD").is_err());
    }

    #[test]
    fn the_order_puts_listed_mounts_first() {
        let keys = ["a", "b", "c", "d"];
        assert_eq!(order_mounts(&keys, &["c".into(), "a".into()]), [2, 0, 1, 3]);
    }

    #[test]
    fn the_roles_are_told_by_the_files_whatever_the_archive() {
        let all = ["DATA/SUN.TXT", "MODELS/GARAGE.BIN", "SOUND/ACCEL3B.OGG", "TRUCK/OMNEON.TRK", "MODELS/AXLE3.BIN"];
        assert!(missing_roles(&all).is_empty(), "one merged archive meets every role");
        assert_eq!(missing_roles(&all[..4]), ["Trucks"]);
        assert_eq!(missing_roles(&["SOUND/ACCEL3B.TXT"]), ["Startup", "Sound", "Trucks"]);
        assert!(!matches_pattern("TRUCK/*.TRK", "TRUCK/SUB/X.TRK") && !matches_pattern("TRUCK/*.TRK", "TRUCK/.TRK"));
        assert_eq!(normal_entry_name("\\data\\sun.txt"), "DATA/SUN.TXT");
        // The startup files in one archive, the rest in another, a track in a third: the first two are needed.
        let split = vec![all[..2].to_vec(), all[2..].to_vec(), vec!["WORLD/TPARK.SIT"]];
        assert_eq!(needed_archives(&split), [true, true, false]);
        assert_eq!(roles_held(&split[1]), ["Sound", "Trucks"]);
    }

    #[test]
    fn the_features_are_told_by_their_files() {
        use crate::settings::Skin;
        let of = |names: &[&str]| GameFeatures::of(|f| names.contains(&f));
        let all: Vec<&str> = CLASSIC_UI_FILES.iter().chain(&COCKPIT_3D_FILES).copied().collect();
        assert_eq!(of(&all), GameFeatures { classic_ui: true, cockpit3d: true });
        // MTM1's UI.POD has only two of the screens, a Community Patch's other names.
        assert!(!of(&["UI/GARAGE.BMP", "UI/RACES.BMP"]).classic_ui && !of(&["UI/START480.BMP"]).classic_ui);
        assert!(!of(&COCKPIT_3D_FILES[..1]).cockpit3d);
        assert!(of(&all).classic_menus(Skin::Auto) && of(&all).classic_menus(Skin::Classic) && !of(&all).classic_menus(Skin::Modern));
        assert!(!of(&[]).classic_menus(Skin::Classic));
    }
}
