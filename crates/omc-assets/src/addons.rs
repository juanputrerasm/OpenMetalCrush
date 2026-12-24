//! The mounted archives for the POD manager and Setup: the install folder and the add-ons (`omc_rules::mounts`)
//! opened in place, in the player's order. Ports, on paths instead of OPFS copies:
//! - OpenMTM2 `src/worker/addon-store.js`: `detectArchiveGame`, `mountAll`, `describeMounts`;
//! - `src/install/inspect-source.js`: `inspectSource` (an install folder) and `inspectGameFolder` (another game's);
//! - `src/install/exe-version.js`: `readExeVersion`.
//!
//! Not ported here: ZIP and 4x4 Evolution Lite (`.LTE`) add-ons, whose payload would have to be held in memory or
//! unpacked.

use crate::install::{find_case_insensitive, mount_file_as};
use crate::pod_ini::{install_path_key, parse_pod_ini};
use crate::pod_set::{Mount, PodSet};
use omc_rules::mounts::{install_key, missing_roles, needed_archives, order_mounts, pod_file_name, Mounts, TRIAL_POD_NAMES};
use openphotex::pod::{pod_path_title, PodArchive, PodEntry};
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use std::path::{Path, PathBuf};

fn is_track_script(e: &PodEntry) -> bool {
    let n = &e.normalized_name;
    n.ends_with(".SIT") || n.ends_with(".SI2") || n.ends_with(".SI3")
}

/// `TRUCK\*.TRK`, a destructible truck's `.TR2`, or `VEHICLE\*.CAR` (`isVehicle`).
fn is_vehicle(e: &PodEntry) -> bool {
    in_folder(e, "TRUCK", ".TRK") || in_folder(e, "TRUCK", ".TR2") || in_folder(e, "VEHICLE", ".CAR")
}

fn in_folder(e: &PodEntry, folder: &str, ext: &str) -> bool {
    let n = &e.normalized_name;
    n.strip_prefix(folder).and_then(|r| r.strip_prefix('/')).is_some_and(|r| !r.contains('/') && r.ends_with(ext) && r.len() > ext.len())
}

/// The game a track script comes from (`sitGame`): "MTM1", "MTM2", "CPR", "EVO1" or "EVO2".
pub fn sit_game(bytes: &[u8], title: &str) -> Option<String> {
    if openphotex::evo::sit::is_evo_sit(bytes) {
        return openphotex::evo::sit::parse_evo_sit(bytes, title).ok().map(|s| format!("EVO{}", s.game));
    }
    let text: String = bytes.iter().map(|&b| b as char).collect();
    let lines: Vec<&str> = text.split("\r\n").flat_map(|l| l.split(['\r', '\n'])).collect();
    let origin = openphotex::mtm::sit::detect_sit_origin(&lines, title);
    serde_json::to_value(origin).ok().and_then(|v| v.as_str().map(String::from))
}

/// The game of an archive from what it holds (`detectArchiveGame`): its first track script, else its Terminal Velocity,
/// Fury3 or Hellbender levels, else its vehicles.
pub fn detect_archive_game(archive: &PodArchive, read: &dyn Fn(&PodEntry) -> Option<Vec<u8>>) -> Option<String> {
    if let Some(e) = archive.entries.iter().find(|e| is_track_script(e)) {
        return sit_game(&read(e)?, &pod_path_title(&e.normalized_name));
    }
    // Terminal Velocity, Fury3 or Hellbender levels (`LEVELS\*.LVL`, OpenPhotex `parseTvLvl`): "TV" (the first two
    // cannot be told apart by their files) or "HB".
    for lvl in archive.entries.iter().filter(|e| in_folder(e, "LEVELS", ".LVL")).take(4) {
        if let Some(level) = read(lvl).and_then(|b| openphotex::tv::lvl::parse_tv_lvl(&b).ok()) {
            if level.complete {
                return Some(if level.origin == openphotex::tv::lvl::TvLvlOrigin::Hb { "HB".into() } else { "TV".into() });
            }
        }
    }
    for car in archive.entries.iter().filter(|e| in_folder(e, "VEHICLE", ".CAR")).take(4) {
        if let Some(bytes) = read(car) {
            if matches!(parse_truck_manifest(&bytes, Some(&pod_path_title(&car.normalized_name))), Ok(TruckManifest::CprCar(_))) {
                return Some("CPR".into());
            }
        }
    }
    for trk in archive.entries.iter().filter(|e| in_folder(e, "TRUCK", ".TRK") || in_folder(e, "TRUCK", ".TR2")).take(4) {
        let Some(bytes) = read(trk) else { continue };
        match parse_truck_manifest(&bytes, Some(&pod_path_title(&trk.normalized_name))) {
            Ok(TruckManifest::Evo(m)) => return Some(format!("EVO{}", m.game)),
            Ok(TruckManifest::Mtm(m)) => {
                let dialect = serde_json::to_value(m.dialect).ok().and_then(|v| v.as_str().map(String::from));
                return Some(if dialect.as_deref() == Some("MTM1") { "MTM1".into() } else { "MTM2".into() });
            }
            _ => {}
        }
    }
    None
}

/// The game of an archive on disk, `None` when it cannot be told or does not open.
pub fn file_game(path: &Path) -> Option<String> {
    let mount = mount_file_as(path, "", "MTM2").ok()?;
    detect_archive_game(&mount.archive, &|e| mount.source.read(e).ok())
}

/// One mounted archive as the POD manager lists it (`describeMounts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountInfo {
    pub key: String,
    pub name: String,
    pub game: Option<String>,
    /// "Install", "<label> folder" or "Added by hand".
    pub source: String,
    pub format: String,
    pub entries: usize,
    pub tracks: usize,
    pub trucks: usize,
    pub size: Option<u64>,
    pub path: PathBuf,
    pub removable: bool,
    pub install: bool,
    /// Listed (in POD.INI, or added in the POD manager) but its file is not there: nothing of it is mounted.
    pub missing: bool,
}

/// Everything mounted (`mountAll`).
pub struct Mounted {
    pub pods: PodSet,
    /// In mount order, as `pods.all_mounts()`.
    pub infos: Vec<MountInfo>,
    /// The install's `POD.INI` keys, in the file's order (for Reload POD.INI).
    pub install_keys: Vec<String>,
    /// Add-ons whose game was learned while mounting: `(key, game)`, for the caller to store.
    pub learned: Vec<(String, String)>,
    pub warnings: Vec<String>,
    /// The archives listed whose files do not exist (`MountInfo::missing`): the install's POD.INI entries not in the
    /// folder, in its order, then the add-ons whose files are gone. For the POD manager to show them as missing.
    pub missing: Vec<MountInfo>,
}

/// A listed archive whose file does not exist, as the POD manager shows it.
fn missing_info(key: String, name: String, source: String, path: PathBuf, removable: bool, install: bool) -> MountInfo {
    MountInfo { key, name, game: None, source, format: String::new(), entries: 0, tracks: 0, trucks: 0, size: None, path, removable, install, missing: true }
}

/// `POD.INI` in a folder, or in its `SYSTEM` folder.
fn pod_ini_in(folder: &Path) -> Option<PathBuf> {
    find_case_insensitive(folder, "POD.INI").or_else(|| find_case_insensitive(folder, "SYSTEM/POD.INI"))
}

/// The install's archives and the add-ons, in the stored order. The install's archives come first in POD.INI
/// order, then the add-ons in the order they were added; `mounts.order` rearranges them. Archives that no longer open
/// are left out with a warning.
///
/// A file is mounted once: an add-on that is a file already mounted (the install's own folder added with Add POD.INI,
/// an archive added twice from one place) is left out with a warning. OpenMTM2 stores a copy of each add-on, so two
/// mounts there are two files; here they would be the same file listed twice.
pub fn mount_all(mounts: &Mounts) -> Mounted {
    let mut warnings = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    let same_file = |seen: &mut Vec<PathBuf>, path: &Path| -> bool {
        let p = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if seen.contains(&p) {
            return true;
        }
        seen.push(p);
        false
    };
    let mut entries: Vec<(Mount, MountInfo)> = Vec::new();
    let mut install_keys = Vec::new();
    let mut missing = Vec::new();
    if let Some(folder) = mounts.folder.as_deref().map(Path::new) {
        let found = inspect_install(folder);
        warnings.extend(found.warnings.iter().cloned());
        for listed in &found.missing {
            let name = pod_file_name(listed).to_uppercase();
            missing.push(missing_info(install_key(listed), name, "Install".into(), folder.join(listed), false, true));
        }
        for (key, path) in &found.files {
            install_keys.push(key.clone());
            if mounts.unmounted.iter().any(|u| u == key) || same_file(&mut seen, path) {
                continue;
            }
            match mount_file_as(path, key, "MTM2") {
                Ok(mut m) => {
                    listed_game(&mut m);
                    // Whether it can be taken out is told by what it holds, below (`needed_archives`).
                    let info = info_of(&m, install_key(key), "Install".into(), path, true, true);
                    entries.push((m, info));
                }
                Err(e) => warnings.push(format!("{key}: {e}")),
            }
        }
    }
    let mut learned = Vec::new();
    for a in &mounts.addons {
        let path = Path::new(&a.path);
        if !path.exists() {
            warnings.push(format!("{} ({}): the file is not there", a.name, a.path));
            let source = match a.source {
                omc_rules::mounts::AddonSource::Folder => format!("{} folder", a.label),
                omc_rules::mounts::AddonSource::Manual => "Added by hand".into(),
            };
            missing.push(missing_info(a.key.clone(), a.name.clone(), source, path.to_path_buf(), true, false));
            continue;
        }
        if same_file(&mut seen, path) {
            warnings.push(format!("{} ({}) is mounted already; listed once", a.name, a.path));
            continue;
        }
        let opened = mount_file_as(path, &a.name, a.game.as_deref().unwrap_or("MTM2"));
        let mut m = match opened {
            Ok(m) => m,
            Err(e) => {
                warnings.push(format!("{} ({}): {e}", a.name, a.path));
                continue;
            }
        };
        let game = match &a.game {
            Some(g) => Some(g.clone()),
            None => {
                let g = detect_archive_game(&m.archive, &|e| m.source.read(e).ok());
                if let Some(g) = &g {
                    learned.push((a.key.clone(), g.clone()));
                }
                g
            }
        };
        m.family = Some(crate::pod_set::game_family(game.as_deref()).into());
        m.game = game;
        let source = match a.source {
            omc_rules::mounts::AddonSource::Folder => format!("{} folder", a.label),
            omc_rules::mounts::AddonSource::Manual => "Added by hand".into(),
        };
        let info = info_of(&m, a.key.clone(), source, path, true, false);
        entries.push((m, info));
    }
    // An archive of the install holding files the game needs that no other mounted archive holds stays (by content,
    // never by name: `omc_rules::mounts::REQUIRED_ROLES`).
    let names: Vec<Vec<String>> = entries.iter().map(|(m, _)| entry_names(m)).collect();
    for ((_, info), needed) in entries.iter_mut().zip(needed_archives(&names)) {
        if info.install && needed {
            info.removable = false;
        }
    }
    let keys: Vec<&str> = entries.iter().map(|(_, i)| i.key.as_str()).collect();
    let order = order_mounts(&keys, &mounts.order);
    let mut slots: Vec<Option<(Mount, MountInfo)>> = entries.into_iter().map(Some).collect();
    let (mut list, mut infos) = (Vec::new(), Vec::new());
    for i in order {
        if let Some((m, info)) = slots[i].take() {
            list.push(m);
            infos.push(info);
        }
    }
    Mounted { pods: PodSet::new(list), infos, install_keys, learned, warnings, missing }
}

/// An archive the install's `POD.INI` lists mounts as the game its contents tell (`detect_archive_game`), as it would
/// added in the POD manager: a 4x4 Evolution track, an MTM1 truck or a CPR car listed there plays as such, with its
/// game's lookups. One that tells nothing (art, sounds, the game's own archives without tracks or trucks) stays MTM2,
/// and so does one told only by its levels (Terminal Velocity, Hellbender): MTM2 patch archives carry stray
/// `LEVELS\*.LVL` files (FIXMORE4.POD) that read as Terminal Velocity levels.
pub fn listed_game(m: &mut Mount) {
    let game = detect_archive_game(&m.archive, &|e| m.source.read(e).ok());
    if let Some(g) = game.filter(|g| !matches!(g.as_str(), "MTM2" | "TV" | "HB")) {
        m.family = Some(crate::pod_set::game_family(Some(&g)).into());
        m.game = Some(g);
    }
}

/// An archive's entry names, normalised (upper case, `/`).
fn entry_names(m: &Mount) -> Vec<String> {
    m.archive.entries.iter().map(|e| e.normalized_name.trim_start_matches('/').to_string()).collect()
}

fn info_of(m: &Mount, key: String, source: String, path: &Path, removable: bool, install: bool) -> MountInfo {
    let e = &m.archive.entries;
    MountInfo {
        key,
        name: m.name.clone(),
        game: m.game.clone(),
        source,
        format: m.archive.format.as_str().to_string(),
        entries: e.len(),
        tracks: e.iter().filter(|x| is_track_script(x)).count(),
        trucks: e.iter().filter(|x| is_vehicle(x)).count(),
        size: std::fs::metadata(path).ok().map(|md| md.len()),
        path: path.to_path_buf(),
        removable,
        install,
        missing: false,
    }
}

/// What an install folder holds (`inspectSource`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstallFound {
    /// Usable: it lists the archives OpenMTM2 needs.
    pub ok: bool,
    /// What the player is told.
    pub message: String,
    /// The archives found, `(POD.INI key, path)`, in POD.INI order.
    pub files: Vec<(String, PathBuf)>,
    /// Listed but not in the folder.
    pub missing: Vec<String>,
    pub warnings: Vec<String>,
    pub exe_version: Option<String>,
    pub trial: bool,
}

/// Look at a Monster Truck Madness 2 folder (`inspectSource` on a folder): its `POD.INI` and the archives it lists,
/// the required ones among them, and MONSTER.EXE's version. Nothing is read beyond the directory and the EXE.
pub fn inspect_install(folder: &Path) -> InstallFound {
    let exe_version = ["MONSTER.EXE", "SYSTEM/MONSTER.EXE", "MONSTERX.EXE"]
        .iter()
        .find_map(|p| find_case_insensitive(folder, p))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| read_exe_version(&b));
    let Some(ini_path) = pod_ini_in(folder) else {
        return InstallFound {
            message: "This folder has no POD.INI, which lists the game's archives. Pick the folder Monster Truck Madness 2 is installed in.".into(),
            exe_version,
            ..Default::default()
        };
    };
    let ini = match std::fs::read(&ini_path) {
        Ok(b) => parse_pod_ini(&String::from_utf8_lossy(&b)),
        Err(e) => return InstallFound { message: format!("{}: {e}", ini_path.display()), exe_version, ..Default::default() },
    };
    let mut files = Vec::new();
    let mut missing = Vec::new();
    for (path, key) in ini.paths.iter().zip(&ini.keys) {
        match crate::install::find_listed(folder, path) {
            Some(p) => files.push((key.clone(), p)),
            None => missing.push(path.clone()),
        }
    }
    let trial = files.iter().any(|(k, _)| TRIAL_POD_NAMES.iter().any(|(t, _)| *t == pod_file_name(k)));
    let mut found = InstallFound { files, missing, warnings: ini.warnings.clone(), exe_version, trial, ..Default::default() };
    if found.files.is_empty() {
        found.message = "None of the archives POD.INI lists are in this folder.".into();
        return found;
    }
    // What the listed archives hold, read from their directories (never their names: the files may be merged into
    // one archive, or come under other names, as OpenMTM2's free pack does).
    let names: Vec<String> = found.files.iter().filter_map(|(k, p)| mount_file_as(p, k, "MTM2").ok()).flat_map(|m| entry_names(&m)).collect();
    let required = missing_roles(&names);
    if !required.is_empty() {
        found.message = omc_rules::mounts::required_roles_message(&required);
        return found;
    }
    found.ok = true;
    let what = if trial { "Monster Truck Madness 2 Trial found." } else { "Monster Truck Madness 2 found." };
    found.message = if found.missing.is_empty() {
        what.into()
    } else {
        format!("Monster Truck Madness 2 found. Missing archives: {}.", found.missing.join(", "))
    };
    found
}

/// Another game's folder (CART Precision Racing, 4x4 Evolution 1 or 2, or more of MTM): the archives its `POD.INI`
/// lists that are present, `(path in the folder, path on disk)`, and the listed ones missing (`inspectGameFolder`).
pub fn inspect_game_folder(folder: &Path) -> Result<(String, Vec<(String, PathBuf)>, Vec<String>), String> {
    let Some(ini_path) = pod_ini_in(folder) else {
        return Err("This folder has no POD.INI, which lists the game's archives. To add single POD files, use the POD manager.".into());
    };
    let ini = parse_pod_ini(&String::from_utf8_lossy(&std::fs::read(&ini_path).map_err(|e| e.to_string())?));
    let mut files = Vec::new();
    let mut missing = Vec::new();
    for path in &ini.paths {
        match find_case_insensitive(folder, &install_path_key(path)) {
            Some(p) => files.push((install_path_key(path), p)),
            None => missing.push(path.clone()),
        }
    }
    if files.is_empty() {
        return Err("None of the archives POD.INI lists are in this folder.".into());
    }
    let label = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Game".into());
    Ok((label, files, missing))
}

/// The version string of a PE file, e.g. "2.00.42", from its version resource (`readExeVersion`).
pub fn read_exe_version(bytes: &[u8]) -> Option<String> {
    let key: Vec<u8> = "FileVersion".bytes().flat_map(|b| [b, 0]).collect();
    if let Some(at) = find(bytes, &key, 0) {
        let mut p = at + key.len();
        while p + 1 < bytes.len() && bytes[p] == 0 && bytes[p + 1] == 0 {
            p += 2;
        }
        let mut out = String::new();
        while p + 1 < bytes.len() && (bytes[p] != 0 || bytes[p + 1] != 0) && out.chars().count() < 32 {
            out.push(char::from_u32(bytes[p] as u32 | (bytes[p + 1] as u32) << 8).unwrap_or('?'));
            p += 2;
        }
        let clean: String = out.chars().map(|c| if c.is_whitespace() || c == ',' { '.' } else { c }).collect();
        let clean = clean.trim_matches('.').to_string();
        let parts: Vec<&str> = clean.split('.').collect();
        if parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
            return Some(normalise(&parts.iter().map(|p| p.parse().unwrap_or(0)).collect::<Vec<u32>>()));
        }
    }
    let sig = [0xbd, 0x04, 0xef, 0xfe];
    let mut from = 0;
    while let Some(i) = find(bytes, &sig, from) {
        from = i + 1;
        if bytes.len() < i + 16 {
            continue;
        }
        let word = |o: usize| u32::from_le_bytes([bytes[i + o], bytes[i + o + 1], bytes[i + o + 2], bytes[i + o + 3]]);
        if word(4) != 0x10000 {
            continue;
        }
        let (ms, ls) = (word(8), word(12));
        return Some(normalise(&[ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff]));
    }
    None
}

/// "2.0.0.42", "2.0.42.0" and "2.00.42" all read "2.00.42".
fn normalise(p: &[u32]) -> String {
    let (major, minor, build) = if p.len() == 4 {
        (p[0], p[1], if p[2] != 0 { p[2] } else { p[3] })
    } else {
        (p[0], p.get(1).copied().unwrap_or(0), p.get(2).copied().unwrap_or(0))
    };
    format!("{major}.{minor:02}.{build:02}")
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_versions_read_from_either_resource() {
        let mut b = vec![0u8; 8];
        b.extend("FileVersion".bytes().flat_map(|c| [c, 0]));
        b.extend([0, 0, 0, 0]);
        b.extend("2.0.0.42".bytes().flat_map(|c| [c, 0]));
        b.extend([0, 0]);
        assert_eq!(read_exe_version(&b).as_deref(), Some("2.00.42"));
        let mut f = vec![0u8; 4];
        f.extend([0xbd, 0x04, 0xef, 0xfe, 0, 0, 1, 0]);
        f.extend((2u32 << 16).to_le_bytes());
        f.extend((52u32 << 16).to_le_bytes());
        assert_eq!(read_exe_version(&f).as_deref(), Some("2.00.52"));
        assert_eq!(read_exe_version(b"nothing"), None);
    }

    #[test]
    fn a_folder_without_pod_ini_is_not_an_install() {
        let dir = std::env::temp_dir().join(format!("omc-addons-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let found = inspect_install(&dir);
        assert!(!found.ok);
        assert!(found.message.contains("no POD.INI"));
        assert!(inspect_game_folder(&dir).is_err());
        std::fs::write(dir.join("pod.ini"), "2\r\nSTARTUP.POD\r\nMISSING.POD\r\n").unwrap();
        let found = inspect_install(&dir);
        assert!(found.message.contains("None of the archives"));
        assert_eq!(found.missing.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The local install, when there is one (`$OPENMTM2_GAMES/mtm2`, else ~/games/mtm2).
    #[test]
    fn the_local_install_mounts_in_place_and_an_archive_can_be_unmounted() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("games")));
        let Some(folder) = root.map(|r| r.join("mtm2")).filter(|f| f.is_dir()) else { return };
        let found = inspect_install(&folder);
        assert!(found.ok, "{}", found.message);
        assert!(found.exe_version.is_some());
        let mut mounts = Mounts { folder: Some(folder.to_string_lossy().into_owned()), ..Default::default() };
        let all = mount_all(&mounts);
        assert_eq!(all.infos.len(), found.files.len());
        assert!(all.infos.iter().all(|i| i.install && i.key.starts_with("install:")));
        // The retail archives, and patch archives carrying stray levels (FIXMORE4.POD), stay MTM2.
        assert!(all.infos.iter().all(|i| i.game.as_deref() == Some("MTM2")), "{:?}", all.infos.iter().map(|i| (&i.name, &i.game)).collect::<Vec<_>>());
        let removable = all.infos.iter().find(|i| i.removable).map(|i| i.key.clone());
        if let Some(key) = removable {
            mounts.remove(&key).unwrap();
            assert_eq!(mount_all(&mounts).infos.len(), found.files.len() - 1);
        }
    }

    /// The tester's report: after Reload POD.INI every archive was listed twice. Reloading lists each archive once,
    /// however often, and the install's own folder added again (Add POD.INI) does not list its archives a second time.
    #[test]
    fn reload_pod_ini_lists_each_archive_once() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("games")));
        let Some(folder) = root.map(|r| r.join("mtm2")).filter(|f| f.is_dir()) else { return };
        let found = inspect_install(&folder);
        let mut mounts = Mounts::default();
        for _ in 0..2 {
            mounts.set_folder(Some(folder.to_string_lossy().into_owned()));
            let keys: Vec<String> = found.files.iter().map(|(k, _)| k.clone()).collect();
            mounts.reload_pod_ini(&keys);
            assert_eq!(mount_all(&mounts).infos.len(), found.files.len());
        }
        let (_, files, _) = inspect_game_folder(&folder).unwrap();
        let files: Vec<(String, String, Option<String>)> = files.into_iter().map(|(n, p)| (n, p.to_string_lossy().into_owned(), Some("MTM2".into()))).collect();
        mounts.add_game_folder("mtm2", &files);
        let all = mount_all(&mounts);
        assert_eq!(all.infos.len(), found.files.len());
        let mut names: Vec<&str> = all.infos.iter().map(|i| i.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), found.files.len());
        assert!(all.warnings.iter().any(|w| w.contains("mounted already")));
    }

    /// The tester's report: an Evolution track or an MTM1 truck archive listed in the install's POD.INI was mounted as
    /// MTM2, so its tracks or trucks were lost; it mounts as its own game, as it would added in the POD manager.
    #[test]
    fn other_games_archives_listed_in_pod_ini_mount_as_their_game() {
        let root = std::env::var_os("OPENMTM2_GAMES").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("games")));
        let Some(root) = root else { return };
        let picks = [("mtm2", "STARTUP.POD", "MTM2"), ("evo2", "SHTBAJA.POD", "EVO2"), ("mtm1", "TRUCK.POD", "MTM1")];
        let found: Vec<(PathBuf, &str, &str)> = picks.iter().filter_map(|(g, f, game)| find_case_insensitive(&root.join(g), f).map(|p| (p, *f, *game))).collect();
        if found.len() < picks.len() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("omc-listed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (path, name, _) in &found {
            #[cfg(unix)]
            std::os::unix::fs::symlink(path, dir.join(name)).unwrap();
            #[cfg(not(unix))]
            std::fs::copy(path, dir.join(name)).unwrap();
        }
        let names: Vec<&str> = found.iter().map(|(_, n, _)| *n).collect();
        std::fs::write(dir.join("POD.INI"), format!("{}\r\n{}\r\n", names.len(), names.join("\r\n"))).unwrap();
        let all = mount_all(&Mounts { folder: Some(dir.to_string_lossy().into_owned()), ..Default::default() });
        for (_, name, game) in &found {
            let info = all.infos.iter().find(|i| i.name.eq_ignore_ascii_case(name)).unwrap();
            assert_eq!(info.game.as_deref(), Some(*game), "{name}");
            assert!(info.install);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_mount_list_mounts_nothing() {
        let m = mount_all(&Mounts::default());
        assert!(m.infos.is_empty() && m.install_keys.is_empty());
    }
}
