//! Mounting the player's install in place, through its `POD.INI`: the desktop's counterpart of OpenMTM2
//! `src/worker/install-store.js` `installMounts`, which mounts the copy it made in the browser's storage.
//!
//! Only each archive's directory is read at mount time; payloads are read from the file when asked for, so a
//! large install costs no memory until its files are used.

use crate::pod_ini::{install_path_key, parse_pod_ini, PodIni, DEFAULT_POD_LIST};
use crate::pod_set::{EntrySource, Mount, PodSet};
use openphotex::pod::{parse_pod_prefix, pod_directory_end, PodEntry};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// A mounted install.
pub struct Install {
    pub folder: PathBuf,
    pub ini: PodIni,
    pub pods: PodSet,
    /// What did not mount and why, for the player to see.
    pub warnings: Vec<String>,
}

/// Mount `folder`'s archives in `POD.INI` order. Archives missing from the folder are skipped, as in
/// OpenMTM2 (the game would fail to mount them); one that is not a POD is skipped with a warning.
pub fn mount_install(folder: &Path) -> io::Result<Install> {
    let ini = match find_case_insensitive(folder, "POD.INI") {
        Some(path) => parse_pod_ini(&String::from_utf8_lossy(&std::fs::read(path)?)),
        None => parse_pod_ini(&format!("{} {}", DEFAULT_POD_LIST.len(), DEFAULT_POD_LIST.join(" "))),
    };
    let mut warnings = ini.warnings.clone();
    let mut mounts = Vec::new();
    for (listed, key) in ini.paths.iter().zip(&ini.keys) {
        let Some(path) = find_listed(folder, listed) else {
            warnings.push(format!("{key} is listed in POD.INI but is not in the folder"));
            continue;
        };
        match mount_file(&path, key) {
            Ok(mount) => mounts.push(mount),
            Err(e) => warnings.push(format!("{key}: {e}")),
        }
    }
    Ok(Install { folder: folder.to_path_buf(), ini, pods: PodSet::new(mounts), warnings })
}

/// One archive on disk as a mount of the base MTM2 install.
pub fn mount_file(path: &Path, name: &str) -> io::Result<Mount> {
    mount_file_as(path, name, "MTM2")
}

/// One archive on disk as a mount of `game` ("MTM2", "MTM1", "EVO1", "EVO2", "CPR"...), in that game's lookup
/// family (`crate::pod_set::game_family`).
pub fn mount_file_as(path: &Path, name: &str, game: &str) -> io::Result<Mount> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    // Read as much of the start as the directory needs, until the answer stops growing (`podDirectoryEnd`).
    let mut prefix = Vec::new();
    loop {
        let want = pod_directory_end(&prefix, size);
        if want as usize <= prefix.len() {
            break;
        }
        prefix = vec![0; want as usize];
        read_exact_at(&file, &mut prefix, 0)?;
    }
    let archive = parse_pod_prefix(&prefix, size).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Mount {
        name: name.into(),
        archive,
        family: Some(crate::pod_set::game_family(Some(game)).into()),
        game: Some(game.into()),
        source: Box::new(FileSource { file }),
    })
}

/// A game folder's archives as OpenMTM2's POD manager adds one (worker/addon-store.js `addGameFolder`, as
/// tools/sim-traces.mjs `gameFolder` reproduces it): its `POD.INI`'s archives in order, else every `.POD` in it sorted
/// by name, all of `game`. `None` when the folder is absent. Archives that do not mount are left out.
pub fn mount_game_folder(folder: &Path, game: &str) -> Option<Vec<Mount>> {
    let files: Vec<String> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let names: Vec<String> = match files.iter().find(|f| f.eq_ignore_ascii_case("POD.INI")) {
        Some(ini) => parse_pod_ini(&String::from_utf8_lossy(&std::fs::read(folder.join(ini)).ok()?)).paths,
        None => {
            let mut pods: Vec<String> = files.iter().filter(|f| f.to_uppercase().ends_with(".POD")).cloned().collect();
            pods.sort();
            pods
        }
    };
    Some(
        names
            .iter()
            .filter_map(|n| files.iter().find(|f| f.to_uppercase() == n.to_uppercase()))
            .filter_map(|f| mount_file_as(&folder.join(f), f, game).ok())
            .collect(),
    )
}

/// Payloads read from the archive's file by offset.
pub struct FileSource {
    file: File,
}

impl EntrySource for FileSource {
    fn read(&self, entry: &PodEntry) -> io::Result<Vec<u8>> {
        let mut out = vec![0; entry.length as usize];
        read_exact_at(&self.file, &mut out, entry.offset as u64)?;
        Ok(out)
    }
    /// 4 MiB at a time, as asset-worker.js reads the POD for its checksum.
    fn for_each_chunk(&self, f: &mut dyn FnMut(&[u8])) -> io::Result<()> {
        const CHUNK: u64 = 4 << 20;
        let len = self.file.metadata()?.len();
        let mut buf = vec![0; CHUNK.min(len) as usize];
        let mut at = 0;
        while at < len {
            let n = CHUNK.min(len - at) as usize;
            read_exact_at(&self.file, &mut buf[..n], at)?;
            f(&buf[..n]);
            at += n as u64;
        }
        Ok(())
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, offset) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// An archive `POD.INI` lists: an absolute path (Kpodman lite's extra POD folders) where it is when it is there,
/// else the path under `folder` (`find_case_insensitive`).
pub fn find_listed(folder: &Path, listed: &str) -> Option<PathBuf> {
    if omc_rules::kpodman_lite::is_absolute_entry(listed) {
        let own = if cfg!(windows) { PathBuf::from(listed) } else { PathBuf::from(listed.replace('\\', "/")) };
        if own.is_file() {
            return Some(own);
        }
    }
    find_case_insensitive(folder, listed)
}

/// `relative` (any case, `/` or `\`) under `folder`, matched component by component without case, as the
/// game's file names are on Windows. `None` when it is not there.
pub fn find_case_insensitive(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut at = folder.to_path_buf();
    for part in install_path_key(relative).split('/').filter(|p| !p.is_empty()) {
        let exact = at.join(part);
        if exact.exists() && exact.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(part)) {
            at = exact;
            continue;
        }
        let found = std::fs::read_dir(&at)
            .ok()?
            .flatten()
            .find(|e| e.file_name().to_string_lossy().to_uppercase() == part)?;
        at = found.path();
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stock() -> Option<PathBuf> {
        let base = std::env::var_os("OPENPHOTEX_GAMES")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(&std::env::var_os("HOME").unwrap_or_default()).join("games"));
        let mtm2 = base.join("mtm2");
        mtm2.exists().then_some(mtm2)
    }

    #[test]
    fn the_stock_install_mounts_in_pod_ini_order() {
        let Some(folder) = stock() else { return };
        let install = mount_install(&folder).unwrap();
        let names: Vec<_> = install.pods.mounts().map(|m| m.name.clone()).collect();
        assert_eq!(names, install.ini.keys.iter().filter(|k| names.contains(k)).cloned().collect::<Vec<_>>());
        assert!(names.len() >= 19, "{names:?} {:?}", install.warnings);
        // The loading screen (OpenMTM2 tests/vfs-catalog.test.mjs): ART\DATA480.RAW, 640 x 480 bytes.
        let raw = install.pods.read("art\\data480.raw").unwrap().expect("ART/DATA480.RAW");
        assert_eq!(raw.len(), 640 * 480);
        assert!(!install.pods.list(&[".SIT"]).is_empty());
    }
}
