//! The POD manager's mtm2.com downloads (`omc_ui::panels::mtm2_browser::Mtm2Host`). Ports OpenMTM2
//! `src/app/pod-downloads.js`, with the desktop's install where the browser has its own store: as Community Patch 4
//! beta 0.55 does (docs/CP4_EXE_ANALYSIS.md 22 in OpenMTM2), a download's PODs are written into the game folder's
//! `NewDownloads` and added at the end of its `pod.ini`; a POD of the same name already there is moved to `PodBackup`
//! first. Each POD is written through a temporary file, then `pod.ini` through `kpodman_lite::save_pod_ini` (which keeps
//! `pod.ini.bak`), so a failed install leaves the old files.
//!
//! In OMC's settings folder (`storage::config_dir`):
//!
//! ```text
//! podmgr/catalog-<kind>s.json   the last catalog read
//! podmgr/catalog-<kind>s.etag   its etag from catalog-version.json
//! podmgr/installed.json         what was installed: "<kind>:<id>" -> { sha256, pods }
//! podmgr/podmgr.ini             [Install] id=: the counter's install id, as CP4 keeps it in system\podmgr.ini
//! podmgr/thumbs/<kind>_<id>.jpg the pictures, kept
//! ```
//!
//! mtm2.com is asked for a kind's catalog at most every five minutes (`RECHECK`); a catalog is downloaded only when
//! its etag changed. Two threads: one for the catalogs and installs (one at a time), one for the thumbnails.

use crate::kpodman_lite::save_pod_ini;
use crate::product;
use crossbeam_channel::{unbounded, Receiver, Sender};
use omc_rules::kpodman_lite::{add_entries, pod_ini_text, read_pod_ini};
use omc_rules::pod_catalog::{
    catalog_url, count_body, install_id_of, is_install_id, match_download, parse_catalog, parse_catalog_version, pods_in_zip, version_url, Catalog, CatalogItem, Kind, Unpacked,
    COUNT_URL, DOWNLOAD_FOLDER, MAX_UNPACKED,
};
use omc_ui::panels::mtm2_browser::{Mtm2Event, Mtm2Host};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

/// How long a kept catalog is trusted (CP4: "mtm2.com was asked recently - try again in a few minutes").
pub const RECHECK: Duration = Duration::from_secs(5 * 60);
/// Where a replaced POD is kept, inside the game folder (CP4's).
pub const BACKUP_FOLDER: &str = "PodBackup";

/// What a request that could not reach mtm2.com says, and an install that was cancelled.
pub const UNREACHABLE: &str = "Can't reach mtm2.com - check your connection";
pub const CANCELLED: &str = "cancelled";

/// Held while an install, or the lobby (`lobby_missing`), writes archives, `pod.ini` or the installed list: the POD
/// manager and the lobby each have a service of their own.
pub fn write_lock() -> MutexGuard<'static, ()> {
    static WRITING: Mutex<()> = Mutex::new(());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

enum Job {
    Catalog(Kind, bool),
    Install(Box<CatalogItem>, String),
}

/// The service the POD manager's mtm2.com tab talks to.
pub struct PodDownloads {
    jobs: Sender<Job>,
    thumbs: Sender<String>,
    events: Receiver<Mtm2Event>,
    /// Where the installed list is kept.
    dir: PathBuf,
    /// Stop the download under way.
    cancel: Arc<AtomicBool>,
}

impl PodDownloads {
    /// The two threads, over `dir` (OMC's settings folder).
    pub fn start(dir: PathBuf) -> PodDownloads {
        let dir = dir.join("podmgr");
        let cancel = Arc::new(AtomicBool::new(false));
        let (jobs, job_rx) = unbounded::<Job>();
        let (thumbs, thumb_rx) = unbounded::<String>();
        let (tx, events) = unbounded::<Mtm2Event>();
        {
            let (dir, tx, cancel) = (dir.clone(), tx.clone(), cancel.clone());
            let _ = std::thread::Builder::new().name("omc-mtm2".into()).spawn(move || {
                let agent = agent();
                for job in job_rx {
                    match job {
                        Job::Catalog(kind, force) => {
                            let _ = tx.send(load_catalog(&agent, &dir, kind, force));
                        }
                        Job::Install(item, root) => {
                            let (kind, id) = (item.kind.unwrap_or(Kind::Track), item.id);
                            let event = match install(&agent, &item, Path::new(&root), &tx, &cancel) {
                                Ok(pods) => {
                                    let _ = write_installed(&dir, &item, &pods);
                                    // mtm2.com's download count, as CP4 keeps it; its answer is not needed.
                                    count_install(&agent, &dir, &item);
                                    Mtm2Event::Installed { kind, id, sha256: item.sha256.clone(), pods }
                                }
                                Err(message) => Mtm2Event::InstallFailed { kind, id, message },
                            };
                            let _ = tx.send(event);
                        }
                    }
                }
            });
        }
        {
            let dir = dir.join("thumbs");
            let _ = std::thread::Builder::new().name("omc-mtm2-thumbs".into()).spawn(move || {
                let agent = agent();
                for url in thumb_rx {
                    let event = match thumb(&agent, &dir, &url) {
                        Some((size, rgba)) => Mtm2Event::Thumb { url, size, rgba },
                        None => Mtm2Event::ThumbFailed { url },
                    };
                    let _ = tx.send(event);
                }
            });
        }
        PodDownloads { jobs, thumbs, events, dir, cancel }
    }
}

impl Mtm2Host for PodDownloads {
    fn load_catalog(&mut self, kind: Kind, force: bool) {
        let _ = self.jobs.send(Job::Catalog(kind, force));
    }
    fn install(&mut self, item: CatalogItem, root: String) {
        self.cancel.store(false, Ordering::Relaxed);
        let _ = self.jobs.send(Job::Install(Box::new(item), root));
    }
    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    fn thumb(&mut self, url: &str) {
        let _ = self.thumbs.send(url.to_string());
    }
    fn poll(&mut self) -> Vec<Mtm2Event> {
        self.events.try_iter().collect()
    }
    fn installed(&self) -> HashMap<(Kind, i64), String> {
        read_installed(&self.dir)
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(format!("{}/{}", product::NAME, product::VERSION))
        .build()
        .into()
}

/// The counter's install id from `podmgr.ini` ([Install] id=), made and written when missing or not valid; None when
/// it cannot be kept (CP4 then sends nothing).
fn install_id(dir: &Path) -> Option<String> {
    let path = dir.join("podmgr.ini");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut section = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.to_ascii_lowercase();
        } else if section == "[install]" {
            if let Some(id) = line.strip_prefix("id=").map(str::trim) {
                if is_install_id(id) {
                    return Some(id.to_string());
                }
            }
        }
    }
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).ok()?;
    let id = install_id_of(bytes);
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&path, format!("[Install]\r\nid={id}\r\n")).ok()?;
    Some(id)
}

/// Tell mtm2.com's download counter about an install, as CP4 does: a form POST with a 5 s timeout, once more on a
/// failure, nothing without an install id. Called only after a fresh download passed its SHA-256 check.
fn count_install(agent: &ureq::Agent, dir: &Path, item: &CatalogItem) {
    let Some(id) = install_id(dir) else { return };
    let body = count_body(item, &id);
    let send = || {
        agent
            .post(COUNT_URL)
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body.as_str())
    };
    if send().is_err() {
        let _ = send();
    }
}

/// A GET's body as text (a catalog file), at most `limit` bytes.
fn get_text(agent: &ureq::Agent, url: &str, limit: u64) -> Result<String, String> {
    let mut r = agent.get(url).call().map_err(unreachable)?;
    r.body_mut().with_config().limit(limit).read_to_string().map_err(|e| e.to_string())
}

/// A request that failed: no connection, or mtm2.com answered with an error.
fn unreachable(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(code) => format!("mtm2.com answered {code}"),
        _ => UNREACHABLE.into(),
    }
}

fn catalog_file(dir: &Path, kind: Kind) -> PathBuf {
    dir.join(format!("catalog-{}s.json", kind.as_str()))
}

fn etag_file(dir: &Path, kind: Kind) -> PathBuf {
    dir.join(format!("catalog-{}s.etag", kind.as_str()))
}

/// Written through a temporary file beside it, so a failed write leaves the old one.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// A kind's catalog (`loadCatalog`): the kept copy while it is fresh (by the etag file's time), else the version file
/// asked and the catalog downloaded only when its etag changed. When mtm2.com cannot be asked the kept copy is shown.
fn load_catalog(agent: &ureq::Agent, dir: &Path, kind: Kind, force: bool) -> Mtm2Event {
    let kept = std::fs::read_to_string(catalog_file(dir, kind)).ok().and_then(|t| parse_catalog(&t, kind).ok());
    let kept_etag = std::fs::read_to_string(etag_file(dir, kind)).ok();
    let checked = std::fs::metadata(etag_file(dir, kind)).and_then(|m| m.modified()).ok();
    let fresh = checked.and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < RECHECK);
    let done = |catalog: Catalog, stale: bool, note: Option<String>| Mtm2Event::Catalog { kind, catalog: Arc::new(catalog), stale, note };
    if let (Some(c), true, false) = (&kept, fresh, force) {
        return done(c.clone(), false, None);
    }
    let asked = (|| -> Result<Option<(Catalog, String)>, String> {
        let version = parse_catalog_version(&get_text(agent, &version_url(), 1 << 20)?)?;
        let etag = version.of(kind).etag.clone();
        if kept.is_some() && kept_etag.as_deref() == Some(etag.as_str()) {
            return Ok(None);
        }
        let text = get_text(agent, &catalog_url(kind), 64 << 20)?;
        let catalog = parse_catalog(&text, kind)?;
        write_atomic(&catalog_file(dir, kind), text.as_bytes()).map_err(|e| e.to_string())?;
        Ok(Some((catalog, etag)))
    })();
    match asked {
        Ok(Some((catalog, etag))) => {
            let _ = write_atomic(&etag_file(dir, kind), etag.as_bytes());
            done(catalog, false, None)
        }
        Ok(None) => {
            // The etag file's time is when mtm2.com was last asked.
            let _ = write_atomic(&etag_file(dir, kind), kept_etag.unwrap_or_default().as_bytes());
            done(kept.expect("kept catalog"), false, None)
        }
        Err(message) => match kept {
            Some(c) => done(c, true, Some(if message.starts_with("Can't reach") { "Can't reach mtm2.com - this is the list from the last visit.".into() } else { message })),
            None => Mtm2Event::CatalogFailed { kind, message },
        },
    }
}

/// Download `item`, check it against the catalog, write its PODs and add them to `pod.ini`. Returns the PODs.
fn install(agent: &ureq::Agent, item: &CatalogItem, root: &Path, tx: &Sender<Mtm2Event>, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    let (kind, id) = (item.kind.unwrap_or(Kind::Track), item.id);
    if !root.is_dir() {
        return Err("The game folder could not be found.".into());
    }
    let mut r = agent.get(&item.url).call().map_err(unreachable)?;
    let total = r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).or(item.size).unwrap_or(0);
    let mut reader = r.body_mut().with_config().limit(MAX_UNPACKED).reader();
    let mut bytes = Vec::with_capacity(total.min(MAX_UNPACKED) as usize);
    let mut chunk = vec![0u8; 64 * 1024];
    let mut last = std::time::Instant::now();
    loop {
        let n = reader.read(&mut chunk).map_err(|_| "The download failed - try again.".to_string())?;
        if n == 0 {
            break;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        bytes.extend_from_slice(&chunk[..n]);
        if last.elapsed() > Duration::from_millis(100) {
            last = std::time::Instant::now();
            let _ = tx.send(Mtm2Event::Progress { kind, id, done: bytes.len() as u64, total });
        }
    }
    let _ = tx.send(Mtm2Event::Checking { kind, id });
    let digest: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if digest != item.sha256 {
        return Err("The download was damaged - try again.".into());
    }
    let files: Vec<Unpacked> = match item.format.as_str() {
        "zip" => pods_in_zip(&bytes).map_err(|e| format!("The download is not a zip the game can read ({e})."))?,
        "m2pod" => return Err("This download is an MTM2 Pack archive, which this version cannot unpack yet - open it on mtm2.com.".into()),
        _ => return Err("The game can't install this one - open it on mtm2.com.".into()),
    };
    let (pods, missing) = match_download(item, files)?;
    if !missing.is_empty() {
        return Err(format!("This download does not contain {}.", missing.join(", ")));
    }
    for pod in &pods {
        if openphotex::pod::parse_pod(&pod.bytes).is_err() {
            return Err(format!("{} in this download is damaged or not a .POD file.", pod.name));
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(CANCELLED.into());
    }
    let _writing = write_lock();
    let folder = root.join(DOWNLOAD_FOLDER);
    std::fs::create_dir_all(&folder).map_err(|e| format!("Could not create the folder for {}: {e}", DOWNLOAD_FOLDER))?;
    for pod in &pods {
        let target = omc_assets::install::find_case_insensitive(&folder, &pod.name).unwrap_or_else(|| folder.join(&pod.name));
        if target.is_file() {
            let backup = root.join(BACKUP_FOLDER);
            std::fs::create_dir_all(&backup).map_err(|e| format!("Could not create the PodBackup folder: {e}"))?;
            std::fs::rename(&target, backup.join(&pod.name)).map_err(|e| format!("Could not move the old {} to PodBackup: {e}", pod.name))?;
        }
        write_atomic(&folder.join(&pod.name), &pod.bytes).map_err(|e| format!("Could not write {}: {e}", pod.name))?;
    }
    let text = crate::kpodman_lite::read_pod_ini_text(root).unwrap_or_default();
    let entries = read_pod_ini(&text);
    let added: Vec<String> = pods.iter().map(|p| format!("{DOWNLOAD_FOLDER}/{}", p.name)).collect();
    save_pod_ini(root, &pod_ini_text(&add_entries(&entries, &added))).map_err(|e| format!("pod.ini could not be written ({e}). Nothing was changed."))?;
    Ok(pods.into_iter().map(|p| p.name).collect())
}

fn read_installed(dir: &Path) -> HashMap<(Kind, i64), String> {
    let Ok(text) = std::fs::read_to_string(dir.join("installed.json")) else { return HashMap::new() };
    let Ok(Value::Object(m)) = serde_json::from_str::<Value>(&text) else { return HashMap::new() };
    m.iter()
        .filter_map(|(k, v)| {
            let (kind, id) = k.split_once(':')?;
            let kind = match kind {
                "track" => Kind::Track,
                "truck" => Kind::Truck,
                _ => return None,
            };
            Some(((kind, id.parse().ok()?), v.get("sha256")?.as_str()?.to_string()))
        })
        .collect()
}

/// `item` added to the installed list as it is on disk now (another service may have added to it).
fn write_installed(dir: &Path, item: &CatalogItem, pods: &[String]) -> std::io::Result<()> {
    let _writing = write_lock();
    let mut out: Map<String, Value> = std::fs::read_to_string(dir.join("installed.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let key = format!("{}:{}", item.kind.map_or("track", Kind::as_str), item.id);
    out.insert(key, json!({ "sha256": item.sha256, "pods": pods, "name": item.name }));
    write_atomic(&dir.join("installed.json"), serde_json::to_string_pretty(&Value::Object(out)).unwrap_or_default().as_bytes())
}

/// A thumbnail: kept on disk by its path on mtm2.com, fetched once; only mtm2.com's pictures are fetched.
fn thumb(agent: &ureq::Agent, dir: &Path, url: &str) -> Option<([usize; 2], Vec<u8>)> {
    let rest = url.strip_prefix("https://mtm2.com/").or_else(|| url.strip_prefix("https://www.mtm2.com/"))?;
    let name: String = rest.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '_' }).collect();
    let path = dir.join(name);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(_) => {
            let mut r = agent.get(url).call().ok()?;
            let b = r.body_mut().with_config().limit(4 << 20).read_to_vec().ok()?;
            let _ = write_atomic(&path, &b);
            b
        }
    };
    decode_jpeg(&bytes)
}

/// A JPEG as RGBA (zune-jpeg), `[width, height]`.
fn decode_jpeg(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let rgba = d.decode().ok()?;
    let info = d.info()?;
    let size = [info.width as usize, info.height as usize];
    (rgba.len() == size[0] * size[1] * 4).then_some((size, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_id_is_made_once_and_kept() {
        let dir = std::env::temp_dir().join(format!("omc-podmgr-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let id = install_id(&dir).expect("an id");
        assert!(is_install_id(&id), "{id}");
        assert_eq!(install_id(&dir).as_deref(), Some(id.as_str()));
        // A kept id that is not valid is replaced.
        std::fs::write(dir.join("podmgr.ini"), "[Install]\r\nid=xyz\r\n").unwrap();
        let again = install_id(&dir).expect("an id");
        assert!(is_install_id(&again) && again != id);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_installed_list_round_trips() {
        let dir = std::env::temp_dir().join(format!("omc-podmgr-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let item = CatalogItem { id: 7, kind: Some(Kind::Truck), sha256: "ab".repeat(32), name: "T".into(), ..Default::default() };
        write_installed(&dir, &item, &["T.POD".into()]).unwrap();
        write_installed(&dir, &CatalogItem { id: 8, ..item.clone() }, &["U.POD".into()]).unwrap();
        let read = read_installed(&dir);
        assert_eq!((read.len(), read.get(&(Kind::Truck, 7))), (2, Some(&item.sha256)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A live install, run by hand (`-- --ignored`): the smallest installable truck into a scratch game folder, its PODs
    /// in NewDownloads and added to pod.ini after the stock entry.
    #[test]
    #[ignore]
    fn mtm2_install_into_a_scratch_folder() {
        use omc_rules::pod_catalog::{install_verdict, SUPPORTED_MINBUILD};
        let root = std::env::temp_dir().join(format!("omc-podmgr-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("POD.INI"), "1\r\nGAME.POD\r\n").unwrap();
        let dir = root.join("cfg");
        let a = agent();
        let Mtm2Event::Catalog { catalog, .. } = load_catalog(&a, &dir, Kind::Truck, true) else { panic!("no catalog") };
        let item = catalog.items.iter().filter(|i| i.format == "zip" && install_verdict(i, SUPPORTED_MINBUILD).is_ok()).min_by_key(|i| i.size).unwrap().clone();
        let (tx, _rx) = unbounded();
        let pods = install(&a, &item, &root, &tx, &AtomicBool::new(false)).unwrap();
        let ini = std::fs::read_to_string(root.join("POD.INI")).unwrap();
        let entries = read_pod_ini(&ini);
        assert_eq!(entries[0], "GAME.POD");
        for p in &pods {
            assert!(root.join(DOWNLOAD_FOLDER).join(p).is_file());
            assert!(entries.contains(&format!("{DOWNLOAD_FOLDER}/{p}")));
        }
        assert!(root.join("POD.INI.bak").is_file());
        eprintln!("installed {} ({}): {pods:?}\n{ini}", item.name, item.id);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A live request, run by hand: `cargo test -p openmetalcrush mtm2_catalog_version -- --ignored`.
    #[test]
    #[ignore]
    fn mtm2_catalog_version() {
        let v = parse_catalog_version(&get_text(&agent(), &version_url(), 1 << 20).unwrap()).unwrap();
        assert!(!v.track.etag.is_empty() && v.truck.count > 0);
    }
}
