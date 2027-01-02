//! Kpodman lite's reading of the disk (`omc_rules::kpodman_lite` holds its rules): the PODs a game folder and the
//! extra POD folders hold, and what each archive carries. Ports KPodman 1.1.1's `Services/PodDiscoveryService.cs`
//! and `Services/PodMetadataService.cs`; the archives and their files are read through OpenPhotex (the track
//! situations, the truck manifests), never parsed here.

use crate::install::{find_case_insensitive, mount_file_as};
use omc_rules::kpodman_lite::{forward_slashes, is_absolute_entry, is_acceptable_pod_path, marked_track_name, path_key, PodContents};
use openphotex::evo::sit::{is_evo_sit, parse_evo_sit};
use openphotex::mtm::sit::parse_mtm_sit;
use openphotex::pod::PodEntry;
use openphotex::truck::manifest::{parse_truck_manifest, TruckManifest};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Every `.pod` under `root` (relative paths) and the extra folders (absolute paths), forward slashes, not in
/// `mounted` (`PodDiscoveryService.Discover`). `depth` levels of subfolders are read: -1 every one, 0 none. Each
/// folder's finds are sorted without case; a folder that cannot be read is skipped.
pub fn discover(root: &Path, extra_folders: &[String], depth: i32, mounted: &[String]) -> Vec<String> {
    let mounted: HashSet<String> = mounted.iter().map(|m| path_key(m)).collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut scan = |folder: &Path, external: bool| {
        if !folder.is_dir() {
            return;
        }
        let mut pods = Vec::new();
        collect(folder, depth, &mut pods);
        pods.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        for pod in pods {
            let entry = if external {
                forward_slashes(&std::path::absolute(&pod).unwrap_or(pod.clone()).to_string_lossy())
            } else {
                forward_slashes(&pod.strip_prefix(folder).unwrap_or(&pod).to_string_lossy())
            };
            if is_acceptable_pod_path(&entry) && !mounted.contains(&path_key(&entry)) && seen.insert(entry.clone()) {
                out.push(entry);
            }
        }
    };
    scan(root, false);
    for f in extra_folders {
        scan(Path::new(f), true);
    }
    out
}

fn collect(folder: &Path, remaining: i32, pods: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(folder) else { return };
    let mut dirs = Vec::new();
    for e in read.flatten() {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
            dirs.push(path);
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pod")) {
            pods.push(path);
        }
    }
    if remaining == 0 {
        return;
    }
    for d in dirs {
        collect(&d, if remaining < 0 { -1 } else { remaining - 1 }, pods);
    }
}

/// The file a `pod.ini` entry names (`ResolveMountedPath`): an absolute entry where it is, else under `root`
/// (case ignored, as on Windows). `None` when it is not on disk.
pub fn resolve(root: &Path, entry: &str) -> Option<PathBuf> {
    if is_absolute_entry(entry) {
        let own = if cfg!(windows) { PathBuf::from(entry) } else { PathBuf::from(entry.replace('\\', "/")) };
        return own.is_file().then_some(own);
    }
    find_case_insensitive(root, entry).filter(|p| p.is_file())
}

/// The names of the files in `root` (for the game's executable, `omc_rules::kpodman_lite::detect_game`).
pub fn root_files(root: &Path) -> Vec<String> {
    std::fs::read_dir(root).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

fn title_stem(title: &str) -> String {
    title.rfind('.').map(|i| title[..i].to_string()).unwrap_or_else(|| title.to_string())
}

/// What an archive holds (`PodMetadataService.ReadMetadata`), on OMC's track rules: every `.SIT`, `.SI2` and `.SI3`
/// a track of its own, named by its situation (OpenPhotex's MTM or 4x4 Evolution reader), "(v6)" for a `.SI3` and
/// "(CP4 rules)" when `WORLD\<level>.CPX` lies in the archive beside `LEVELS\<level>.LVL`; every `.TRK` a truck named
/// by its manifest. `None` when the file is not there; empty when it does not open (the contents are decoration).
pub fn pod_contents(path: &Path) -> Option<PodContents> {
    if !path.is_file() {
        return None;
    }
    let Ok(mount) = mount_file_as(path, "", "MTM2") else { return Some(PodContents::default()) };
    let entries = &mount.archive.entries;
    let has = |name: &str| entries.iter().any(|e| e.normalized_name.trim_start_matches('/') == name);
    let read = |e: &PodEntry| mount.source.read(e).unwrap_or_default();
    // The files the game needs that it holds (`omc_rules::mounts::REQUIRED_ROLES`): whether it can be taken out.
    let required_files = entries.iter().map(|e| e.normalized_name.trim_start_matches('/').to_string()).filter(|n| omc_rules::mounts::is_required_file(n)).collect();
    let mut c = PodContents { required_files, ..Default::default() };
    for e in entries {
        let n = &e.normalized_name;
        let si3 = n.ends_with(".SI3");
        if !(n.ends_with(".SIT") || n.ends_with(".SI2") || si3) {
            continue;
        }
        let bytes = read(e);
        let fallback = title_stem(e.name.rsplit(['/', '\\']).next().unwrap_or(&e.title));
        let (name, level) = if is_evo_sit(&bytes) {
            match parse_evo_sit(&bytes, &e.title) {
                Ok(s) => (Some(s.track_name), s.lvl_name),
                Err(_) => (None, String::new()),
            }
        } else {
            let s = parse_mtm_sit(&bytes, &e.title, 8192.0);
            (s.track_name, s.lvl_name)
        };
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or(fallback);
        let level = title_stem(level.rsplit(['/', '\\']).next().unwrap_or("")).to_uppercase();
        let rules = !level.is_empty() && has(&format!("LEVELS/{level}.LVL")) && has(&format!("WORLD/{level}.CPX"));
        c.tracks.push(marked_track_name(&name, si3, rules));
        c.track_titles.push(e.title.clone());
    }
    // Of a `.TRK` and a `.TR2` of one name one stands for both, as in the catalogue: the `.TRK` if it has parts itself.
    let names: Vec<&str> = entries.iter().map(|e| e.normalized_name.as_str()).collect();
    let beside = |n: &str, own: &str, other: &str| n.strip_suffix(own).map(|stem| format!("{stem}{other}")).filter(|n| names.contains(&n.as_str()));
    let whole: Vec<&str> = entries
        .iter()
        .filter(|e| beside(&e.normalized_name, ".TRK", ".TR2").is_some() && openphotex::truck::tr2::is_mtm_truck_with_parts(&read(e)))
        .map(|e| e.normalized_name.as_str())
        .collect();
    let listed = |n: &str| match (beside(n, ".TRK", ".TR2"), beside(n, ".TR2", ".TRK")) {
        (Some(_), _) => whole.contains(&n),
        (_, Some(trk)) => !whole.contains(&trk.as_str()),
        _ => n.ends_with(".TRK") || n.ends_with(".TR2"),
    };
    for e in entries.iter().filter(|e| listed(&e.normalized_name)) {
        let bytes = read(e);
        let name = match parse_truck_manifest(&bytes, Some(&e.title)) {
            Ok(TruckManifest::Mtm(m)) => m.truck_name,
            Ok(TruckManifest::Evo(m)) => m.truck_name,
            Ok(TruckManifest::CprCar(m)) => m.truck_name,
            Err(_) => String::new(),
        };
        let name = Some(name.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| title_stem(e.name.rsplit(['/', '\\']).next().unwrap_or(&e.title)));
        c.trucks.push(name);
        c.truck_titles.push(e.title.clone());
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::pod::{write_pod1, Pod1Entry};

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("omc-kpl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pod(path: &Path, files: &[(&str, &[u8])]) {
        let entries: Vec<Pod1Entry> = files.iter().map(|(n, d)| Pod1Entry { name: n, data: d, palette_name: None }).collect();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, write_pod1("test", &entries).unwrap()).unwrap();
    }

    // KPodman.Tests Services/PodDiscoveryServiceTests.cs.
    #[test]
    fn discovery_by_depth_with_extra_folders_and_spaces() {
        let dir = scratch("discover");
        let root = dir.join("game");
        for f in ["root.pod", "Stock/startup.pod", "Stock/deep/deeper.pod", "my pods/a b.pod", "upper.POD", "notes.txt"] {
            std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap();
            std::fs::write(root.join(f), b"x").unwrap();
        }
        let extra = dir.join("extra folder");
        std::fs::create_dir_all(&extra).unwrap();
        std::fs::write(extra.join("custom.pod"), b"x").unwrap();
        assert_eq!(discover(&root, &[], 0, &[]), ["root.pod", "upper.POD"]);
        assert_eq!(discover(&root, &[], 1, &[]), ["my pods/a b.pod", "root.pod", "Stock/startup.pod", "upper.POD"]);
        let all = discover(&root, &[extra.to_string_lossy().into_owned(), dir.join("gone").to_string_lossy().into_owned()], -1, &["STOCK\\STARTUP.POD".into()]);
        assert_eq!(all.len(), 5, "{all:?}");
        assert!(all.contains(&"Stock/deep/deeper.pod".to_string()) && !all.contains(&"Stock/startup.pod".to_string()));
        let custom = all.iter().find(|e| e.ends_with("custom.pod")).unwrap();
        assert!(is_absolute_entry(custom) && custom.contains("extra folder"));
        assert_eq!(resolve(&root, custom).unwrap(), PathBuf::from(custom));
        assert!(resolve(&root, "STOCK/Deep/DEEPER.pod").is_some());
        assert!(resolve(&root, "gone.pod").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn contents_read_through_openphotex() {
        let dir = scratch("contents");
        let sit = b"bigarena.lvl\r\nRace Track Name\r\nThe Big Arena\r\n";
        pod(
            &dir.join("a.pod"),
            &[
                ("WORLD\\BIG.SI3", sit),
                ("WORLD\\BIG.SIT", sit),
                ("LEVELS\\BIGARENA.LVL", b"x"),
                ("WORLD\\BIGARENA.CPX", b"x"),
                ("TRUCK\\BIGFOOT.TRK", b"MTM2 truckName\r\nBigfoot 15\r\n"),
            ],
        );
        let c = pod_contents(&dir.join("a.pod")).unwrap();
        assert_eq!(c.track_titles, ["BIG.SI3", "BIG.SIT"]);
        assert_eq!(c.truck_titles, ["BIGFOOT.TRK"]);
        assert_eq!(c.trucks, ["Bigfoot 15"]);
        assert!(c.tracks[0].ends_with("(v6, CP4 rules)"), "{:?}", c.tracks);
        assert!(c.tracks[1].ends_with("(CP4 rules)") && !c.tracks[1].contains("v6"), "{:?}", c.tracks);
        assert!(pod_contents(&dir.join("gone.pod")).is_none());
        std::fs::write(dir.join("bad.pod"), b"not a pod").unwrap();
        assert!(pod_contents(&dir.join("bad.pod")).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
