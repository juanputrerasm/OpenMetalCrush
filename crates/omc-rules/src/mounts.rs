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

/// The archives OpenMTM2 needs to run (`REQUIRED_PODS`).
pub const REQUIRED_PODS: [&str; 6] = ["STARTUP.POD", "MUSIC.POD", "SOUND.POD", "COCKPIT.POD", "TRUCK2.POD", "UI.POD"];
/// The trial's names for them (`TRIAL_POD_NAMES`).
pub const TRIAL_POD_NAMES: [(&str, &str); 4] = [("MUSICX.POD", "MUSIC.POD"), ("SOUNDX.POD", "SOUND.POD"), ("TRUCK2X.POD", "TRUCK2.POD"), ("UIX.POD", "UI.POD")];

/// The file name of an install path, upper case (`podFileName`).
pub fn pod_file_name(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches('/').to_uppercase().rsplit('/').next().unwrap_or("").to_string()
}

/// The role of an archive: the trial's names as the full game's (`podRole`).
pub fn pod_role(path: &str) -> String {
    let name = pod_file_name(path);
    TRIAL_POD_NAMES.iter().find(|(t, _)| *t == name).map(|(_, r)| r.to_string()).unwrap_or(name)
}

/// `isRequiredPod`.
pub fn is_required_pod(path: &str) -> bool {
    REQUIRED_PODS.contains(&pod_role(path).as_str())
}

/// The required archives none of `paths` is (`missingRequiredPods`).
pub fn missing_required_pods<S: AsRef<str>>(paths: &[S]) -> Vec<&'static str> {
    let have: Vec<String> = paths.iter().map(|p| pod_role(p.as_ref())).collect();
    REQUIRED_PODS.iter().copied().filter(|r| !have.iter().any(|h| h == r)).collect()
}

/// What the player is told when an install lacks some of them (`requiredPodsMessage`).
pub fn required_pods_message(missing: &[&str]) -> String {
    let verb = if missing.len() == 1 { "is" } else { "are" };
    format!(
        "OpenMTM2 needs {} to run, and {} {verb} not there. Pick a Monster Truck Madness 2 folder whose POD.INI lists them all.",
        REQUIRED_PODS.join(", "),
        missing.join(", ")
    )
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
            if is_required_pod(name) {
                return Err(format!("{} is needed to run OpenMTM2 and cannot be removed.", pod_file_name(name)));
            }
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
        assert!(m.remove("install:UIX.POD").is_err());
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
        assert_eq!(missing_required_pods(&["STARTUP.POD", "MUSICX.POD", "sound.pod", "COCKPIT.POD", "UI.POD"]), ["TRUCK2.POD"]);
    }
}
