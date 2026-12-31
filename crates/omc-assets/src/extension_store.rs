//! The extensions the mounted archives hold (OpenMTM2 `src/worker/extension-store.js` and `src/app/extensions.js`):
//! `EXT\<folder>\EXT.JSON` and the files beside it, always from the archive that holds the manifest. The format's rules
//! are `omc_rules::extensions::format`.

use crate::install::mount_file_as;
use crate::pod_set::{Mount, PodSet};
use omc_rules::extensions::format::{read_manifest, ExtensionPod, ImportedManifest, InstalledExtension};
use omc_rules::extensions::mutators::{mutators_for, RaceMutator};
use omc_rules::settings::Settings;
use omc_rules::strings::Notice;
use openphotex::pod::{write_pod1, Pod1Entry, PodEntry};
use std::path::Path;

/// More than any manifest, code or table of words needs: a file past it is not read.
const MOST_BYTES: u32 = 2 * 1024 * 1024;

fn path_of(e: &PodEntry) -> &str {
    e.normalized_name.trim_start_matches('/')
}

/// The folder (upper case) an entry is the manifest of.
fn manifest_folder(e: &PodEntry) -> Option<&str> {
    let folder = path_of(e).strip_prefix("EXT/")?.strip_suffix("/EXT.JSON")?;
    ((1..=8).contains(&folder.len()) && folder.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(folder)
}

fn in_folder<'m>(m: &'m Mount, folder: &str) -> impl Iterator<Item = &'m PodEntry> {
    let start = format!("EXT/{}/", folder.to_uppercase());
    m.archive.entries.iter().filter(move |e| path_of(e).starts_with(&start))
}

fn file_in<'m>(m: &'m Mount, folder: &str, name: &str) -> Option<&'m PodEntry> {
    let path = format!("EXT/{}/{name}", folder.to_uppercase());
    m.archive.entries.iter().find(|e| path_of(e) == path)
}

fn read_text(m: &Mount, e: Option<&PodEntry>) -> Option<String> {
    let e = e.filter(|e| e.length <= MOST_BYTES)?;
    let text = String::from_utf8_lossy(&m.source.read(e).ok()?).into_owned();
    // The byte order mark some editors add, which the format does not allow.
    Some(text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text))
}

/// The extensions of one archive, in its directory's order (`extensionsInArchive`).
pub fn extensions_in_archive(m: &Mount, pod: &ExtensionPod) -> Vec<InstalledExtension> {
    let folders = m.archive.entries.iter().filter_map(|e| manifest_folder(e).map(|f| (e, f)));
    folders
        .map(|(entry, folder)| {
            let (manifest, mut problem) = read_manifest(&read_text(m, Some(entry)).unwrap_or_default());
            let code = file_in(m, folder, "MAIN.JS");
            if problem.is_none() && code.is_some_and(|c| c.length > MOST_BYTES) {
                problem = Some(Notice::plain("Its MAIN.JS is too large."));
            }
            InstalledExtension {
                id: manifest.as_ref().map(|m| m.id.clone()),
                manifest,
                problem,
                hidden_by: None,
                has_code: code.is_some(),
                words: read_text(m, file_in(m, folder, "LANG.JSON")),
                pod: pod.clone(),
                other_files: m.archive.entries.len() - in_folder(m, folder).count(),
                folder: folder.to_lowercase(),
            }
        })
        .collect()
}

/// Every extension of the mounts, in mount order (`installedExtensions`). A second copy of an id names the archive of
/// the one that is used.
pub fn installed_extensions<'m>(mounts: impl IntoIterator<Item = (&'m Mount, ExtensionPod)>) -> Vec<InstalledExtension> {
    let mut out: Vec<InstalledExtension> = Vec::new();
    for (m, pod) in mounts {
        for mut found in extensions_in_archive(m, &pod) {
            if found.problem.is_none() {
                found.hidden_by = out.iter().find(|o| o.id == found.id && o.problem.is_none() && o.hidden_by.is_none()).map(|o| o.pod.name.clone());
            }
            out.push(found);
        }
    }
    out
}

/// The extensions of an archive on disk, before it is added (`inspectExtensionFiles`).
pub fn inspect_extension_file(path: &Path) -> Result<Vec<InstalledExtension>, String> {
    let m = mount_file_as(path, "", "MTM2").map_err(|e| e.to_string())?;
    Ok(extensions_in_archive(&m, &ExtensionPod::default()))
}

/// An extension's `MAIN.JS`, or None when it has none (`extensionCode`).
pub fn extension_code(m: &Mount, folder: &str) -> Option<String> {
    read_text(m, file_in(m, folder, "MAIN.JS"))
}

/// The mounts and the extensions in them; an archive's place among the mounts is its key here.
fn records_of(pods: &PodSet) -> (Vec<&Mount>, Vec<InstalledExtension>) {
    let mounts: Vec<&Mount> = pods.all_mounts().collect();
    let records = installed_extensions(mounts.iter().enumerate().map(|(i, m)| (*m, ExtensionPod { key: i.to_string(), name: m.name.clone(), removable: false })));
    (mounts, records)
}

/// The archive and record of the copy of `id` that is used.
fn used<'a>(mounts: &[&'a Mount], records: &'a [InstalledExtension], id: &str) -> Option<(&'a Mount, &'a InstalledExtension)> {
    let record = records.iter().find(|r| r.id.as_deref() == Some(id) && r.problem.is_none() && r.hidden_by.is_none())?;
    Some((mounts.get(record.pod.key.parse::<usize>().ok()?)?, record))
}

/// A sound of the extension `id` by the name it has in the manifest, or None (`extensionSound`): what the race's audio is
/// asked for as `EXT:<id>:<sound>` (omc-sim `sound_name`).
pub fn extension_sound(pods: &PodSet, name: &str) -> Option<Vec<u8>> {
    let (id, sound) = name.strip_prefix("EXT:")?.split_once(':')?;
    let (mounts, records) = records_of(pods);
    let (mount, record) = used(&mounts, &records, id)?;
    let (_, file) = record.manifest.as_ref()?.sounds.iter().find(|(name, _)| name == sound)?;
    let entry = file_in(mount, &record.folder, &file.to_uppercase()).filter(|e| e.length <= MOST_BYTES)?;
    mount.source.read(entry).ok()
}

/// An extension alone in a POD1 (`exportExtension`), its EXT.JSON's text passed through `manifest_text`.
pub fn export_extension(m: &Mount, folder: &str, manifest: &ImportedManifest, manifest_text: impl Fn(&str) -> Option<String>) -> Result<Vec<u8>, String> {
    let mut files: Vec<(String, Vec<u8>, bool)> = Vec::new();
    for e in in_folder(m, folder) {
        files.push((path_of(e).replace('/', "\\"), m.source.read(e).map_err(|e| e.to_string())?, manifest_folder(e).is_some()));
    }
    for (_, data, _) in files.iter_mut().filter(|f| f.2) {
        if let Some(text) = manifest_text(String::from_utf8_lossy(data).trim_start_matches('\u{feff}')) {
            *data = text.into_bytes();
        }
    }
    // The archive's comment holds the game's own characters only.
    let comment: String = manifest.name.chars().filter(|c| (' '..='~').contains(c)).take(60).collect();
    let comment = if comment.trim().is_empty() { manifest.id.as_str() } else { comment.trim() };
    let entries: Vec<Pod1Entry> = files.iter().map(|(name, data, _)| Pod1Entry { name, data, palette_name: None }).collect();
    write_pod1(comment, &entries).map_err(|e| e.to_string())
}

/// The imported mutators a race runs, with their code (`raceMutators`).
pub fn race_mutators(pods: &PodSet, settings: &Settings, version: &str, physics: &str) -> Vec<RaceMutator> {
    let (mounts, records) = records_of(pods);
    let mut chosen = mutators_for(&records, settings, version, physics);
    for c in &mut chosen {
        c.source = used(&mounts, &records, &c.id).and_then(|(m, r)| extension_code(m, &r.folder));
    }
    chosen
}
