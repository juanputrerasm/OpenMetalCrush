//! The lobby's missing tracks and trucks, looked for on this machine and on mtm2.com and installed without leaving the
//! game. Ports OpenMTM2 `src/app/lobby-missing.js` (`omc_rules::lobby_missing` has the rules), and adds what Community
//! Patch 4 beta 0.56 does with a game folder: a POD that is in it and not in its `pod.ini` is switched on.
//!
//! One for the app, kept by `net::Net` and run in the menus only ([`LobbyMissing::frame`]), so a download goes on while
//! the player is on another screen, and one that ends during a race is mounted after it. The downloads run one at a
//! time, in the order asked, on the service the POD manager uses (`pod_downloads`), started when first needed. The
//! catalogs and the folder's contents are held only while a row is being looked for.

use crate::pod_downloads::{write_lock, CANCELLED, UNREACHABLE};
use crossbeam_channel::{bounded, Receiver, TryRecvError};
use omc_rules::kpodman_lite::{add_entries, pod_ini_text, read_pod_ini, Preferences};
use omc_rules::lobby_missing::{find_item, lists_files, may_differ, name_taken, other_kind, Missing};
use omc_rules::pod_catalog::{install_verdict, Catalog, CatalogItem, Kind, DOWNLOAD_FOLDER, SUPPORTED_MINBUILD};
use omc_rules::truck_files::truck_stem;
use omc_ui::bitmap::net::{MissingAction, MissingRow};
use omc_ui::panels::mtm2_browser::{size_text, Mtm2Event, Mtm2Host};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What is known of a missing file.
#[derive(Debug, Clone, PartialEq)]
enum State {
    Looking,
    /// In the game folder, not in `pod.ini`: the entry to add.
    Off(String),
    /// On mtm2.com, and whether it may be another version than the host's.
    Found(bool),
    /// mtm2.com does not list it.
    Nowhere,
    /// Listed, but not installed from here: why.
    Cannot(&'static str),
    Unreachable,
    /// Another archive here has the POD's name.
    Taken,
    Queued,
    Downloading(u64),
    Checking,
    /// Written: gone once the archives are mounted again.
    Installing,
    Failed(String),
}

impl State {
    fn busy(&self) -> bool {
        matches!(self, State::Queued | State::Downloading(_) | State::Checking | State::Installing)
    }
}

struct Row {
    missing: Missing,
    state: State,
    item: Option<CatalogItem>,
}

/// A kind's catalog while rows are looked for.
enum Listing {
    Asked { forced: bool },
    Ready(Arc<Catalog>),
    /// None that says its items' files: mtm2.com out of reach, or why.
    Bad { unreachable: bool, message: String },
}

/// The PODs of the game folder that `pod.ini` leaves out, with the tracks and trucks each holds.
type Unlisted = Vec<(String, Vec<String>)>;

enum Scan {
    Running(Receiver<Unlisted>),
    Done(Unlisted),
}

pub struct LobbyMissing {
    start: fn() -> Box<dyn Mtm2Host>,
    preferences: fn() -> Preferences,
    host: Option<Box<dyn Mtm2Host>>,
    rows: Vec<Row>,
    listings: HashMap<Kind, Listing>,
    scan: Option<Scan>,
    /// Ask mtm2.com again even when the kept catalog is fresh (Retry).
    force: bool,
    /// The row being downloaded (its kind and file), and whether it was cancelled.
    running: Option<(Kind, String, bool)>,
    /// `pod.ini` changed: mount again.
    changed: bool,
    /// The archives were mounted again: what is still missing is looked for again.
    again: bool,
}

impl Default for LobbyMissing {
    fn default() -> Self {
        LobbyMissing::new(
            || Box::new(crate::pod_downloads::PodDownloads::start(crate::storage::config_dir())),
            || crate::kpodman_lite::load_preferences(&crate::storage::config_dir(), None).0,
        )
    }
}

impl LobbyMissing {
    fn new(start: fn() -> Box<dyn Mtm2Host>, preferences: fn() -> Preferences) -> LobbyMissing {
        LobbyMissing { start, preferences, host: None, rows: Vec::new(), listings: HashMap::new(), scan: None, force: false, running: None, changed: false, again: false }
    }

    /// The archives were mounted again.
    pub fn archives_changed(&mut self) {
        self.again = true;
    }

    /// One frame in the menus: what is missing now (nothing out of a game), and the game folder. True when `pod.ini`
    /// changed, so the archives must be mounted again.
    pub fn frame(&mut self, missing: Vec<Missing>, root: &Path) -> bool {
        self.update(missing);
        self.take_events();
        self.settle(root);
        self.next(root);
        let changed = std::mem::take(&mut self.changed);
        // Also when the mounting fails: the row then says what it is again.
        self.again |= changed;
        changed
    }

    /// The rows against what is missing now: new ones are looked for, the ones no longer missing go.
    fn update(&mut self, missing: Vec<Missing>) {
        if missing.is_empty() && self.rows.is_empty() {
            self.again = false;
            return;
        }
        let same = |r: &Missing, m: &Missing| r.kind == m.kind && r.file == m.file;
        // Being downloaded: it ends as it was asked to, and goes then. Out of the game it is stopped.
        if missing.is_empty() {
            self.cancel_running();
        }
        let running = self.running.as_ref().map(|(k, f, _)| (*k, f.clone()));
        self.rows.retain(|r| missing.iter().any(|m| same(&r.missing, m)) || running.as_ref().is_some_and(|(k, f)| *k == r.missing.kind && *f == r.missing.file));
        for m in missing {
            match self.rows.iter_mut().find(|r| same(&r.missing, &m)) {
                Some(r) => {
                    // The host's checksum came, or changed: another item may be the right one.
                    if r.missing.crc != m.crc && !r.state.busy() {
                        r.state = State::Looking;
                    }
                    r.missing = m;
                }
                None => self.rows.push(Row { missing: m, state: State::Looking, item: None }),
            }
        }
        if std::mem::take(&mut self.again) {
            for r in &mut self.rows {
                if matches!(r.state, State::Installing | State::Off(_) | State::Taken | State::Failed(_)) {
                    r.state = State::Looking;
                }
            }
        }
    }

    fn host(&mut self) -> &mut Box<dyn Mtm2Host> {
        let start = self.start;
        self.host.get_or_insert_with(start)
    }

    fn row(&mut self, kind: Kind, file: &str) -> Option<&mut Row> {
        self.rows.iter_mut().find(|r| r.missing.kind == kind && r.missing.file == file)
    }

    fn cancel_running(&mut self) {
        if let (Some(r), Some(h)) = (self.running.as_mut(), self.host.as_mut()) {
            if !r.2 {
                r.2 = true;
                h.cancel();
            }
        }
    }

    fn take_events(&mut self) {
        let Some(host) = self.host.as_mut() else { return };
        for e in host.poll() {
            match e {
                Mtm2Event::Catalog { kind, catalog, stale, note } => {
                    let Some(Listing::Asked { forced }) = self.listings.get(&kind) else { continue };
                    let next = if lists_files(&catalog) {
                        Listing::Ready(catalog)
                    } else if !forced {
                        // One kept from before mtm2.com listed the files says nothing about them.
                        self.host().load_catalog(kind, true);
                        Listing::Asked { forced: true }
                    } else {
                        Listing::Bad { unreachable: stale, message: note.unwrap_or_default() }
                    };
                    self.listings.insert(kind, next);
                }
                Mtm2Event::CatalogFailed { kind, message } => {
                    if matches!(self.listings.get(&kind), Some(Listing::Asked { .. })) {
                        self.listings.insert(kind, Listing::Bad { unreachable: message == UNREACHABLE, message });
                    }
                }
                Mtm2Event::Progress { done, total, .. } => self.set_running(State::Downloading((done * 100).checked_div(total).unwrap_or(0).min(100))),
                Mtm2Event::Checking { .. } => self.set_running(State::Checking),
                Mtm2Event::Installed { .. } => {
                    self.set_running(State::Installing);
                    self.running = None;
                    self.changed = true;
                }
                Mtm2Event::InstallFailed { message, .. } => {
                    let state = match message.as_str() {
                        CANCELLED => None,
                        UNREACHABLE => Some(State::Unreachable),
                        _ => Some(State::Failed(message)),
                    };
                    if let Some((kind, file, _)) = self.running.take() {
                        if let Some(r) = self.row(kind, &file) {
                            r.state = state.unwrap_or_else(|| found(r));
                        }
                    }
                }
                Mtm2Event::Thumb { .. } | Mtm2Event::ThumbFailed { .. } => {}
            }
        }
    }

    fn set_running(&mut self, state: State) {
        if let Some((kind, file, _)) = self.running.clone() {
            if let Some(r) = self.row(kind, &file) {
                r.state = state;
            }
        }
    }

    /// Answer the rows being looked for: the game folder first, then the file's own catalog, then the other kind's.
    fn settle(&mut self, root: &Path) {
        if !self.rows.iter().any(|r| r.state == State::Looking) {
            self.listings.clear();
            self.scan = None;
            self.force = false;
            return;
        }
        match &self.scan {
            None => self.scan = Some(Scan::Running(scan_folder(root.to_path_buf(), self.preferences))),
            Some(Scan::Running(rx)) => match rx.try_recv() {
                Ok(list) => self.scan = Some(Scan::Done(list)),
                Err(TryRecvError::Disconnected) => self.scan = Some(Scan::Done(Vec::new())),
                Err(TryRecvError::Empty) => {}
            },
            Some(Scan::Done(_)) => {}
        }
        for i in 0..self.rows.len() {
            if self.rows[i].state != State::Looking {
                continue;
            }
            let Some(Scan::Done(unlisted)) = &self.scan else { return };
            let m = self.rows[i].missing.clone();
            if let Some((entry, _)) = unlisted.iter().find(|(_, files)| files.iter().any(|f| holds(&m, f))) {
                self.rows[i].state = State::Off(entry.clone());
                continue;
            }
            let Some((state, item)) = self.look(&m) else { continue };
            self.rows[i].state = state;
            self.rows[i].item = item;
        }
    }

    /// What mtm2.com has of a file, or `None` while a catalog is on its way.
    fn look(&mut self, m: &Missing) -> Option<(State, Option<CatalogItem>)> {
        for kind in [m.kind, other_kind(m.kind)] {
            match self.listings.get(&kind) {
                None => {
                    let forced = self.force;
                    self.host().load_catalog(kind, forced);
                    self.listings.insert(kind, Listing::Asked { forced });
                    return None;
                }
                Some(Listing::Asked { .. }) => return None,
                Some(_) => {}
            }
            if find_item(m, &|k| self.catalog(k)).is_some_and(|f| f.installable) {
                break;
            }
        }
        if let Some(f) = find_item(m, &|k| self.catalog(k)) {
            let state = install_verdict(f.item, SUPPORTED_MINBUILD).map_or_else(State::Cannot, |()| State::Found(may_differ(m, f.item)));
            return Some((state, Some(f.item.clone())));
        }
        let bad = |k: Kind| match self.listings.get(&k) {
            Some(Listing::Bad { unreachable, message }) => Some((*unreachable, message.clone())),
            _ => None,
        };
        let bads: Vec<(bool, String)> = [m.kind, other_kind(m.kind)].into_iter().filter_map(bad).collect();
        let state = if bads.iter().any(|b| b.0) {
            State::Unreachable
        } else {
            bads.into_iter().find(|b| !b.1.is_empty()).map_or(State::Nowhere, |b| State::Failed(b.1))
        };
        Some((state, None))
    }

    fn catalog(&self, kind: Kind) -> Option<&Catalog> {
        match self.listings.get(&kind) {
            Some(Listing::Ready(c)) => Some(c),
            _ => None,
        }
    }

    /// Start the next download asked for.
    fn next(&mut self, root: &Path) {
        if self.running.is_some() || self.changed {
            return;
        }
        let Some(r) = self.rows.iter_mut().find(|r| r.state == State::Queued) else { return };
        let Some(item) = r.item.clone() else {
            r.state = State::Looking;
            return;
        };
        if name_taken(&item, &names_here(root, &item)).is_some() {
            r.state = State::Taken;
            return;
        }
        r.state = State::Downloading(0);
        self.running = Some((r.missing.kind, r.missing.file.clone(), false));
        self.host().install(item, root.to_string_lossy().into_owned());
    }

    /// A row's button.
    pub fn act(&mut self, key: &str, action: &MissingAction, root: &Path) {
        let Some(i) = self.rows.iter().position(|r| key_of(&r.missing) == key) else { return };
        let r = &mut self.rows[i];
        match (action, r.state.clone()) {
            (MissingAction::Download, State::Found(_)) => r.state = State::Queued,
            (MissingAction::Retry, State::Failed(_)) if r.item.is_some() => r.state = State::Queued,
            (MissingAction::Retry, State::Failed(_) | State::Unreachable) => {
                r.state = State::Looking;
                r.item = None;
                self.listings.clear();
                self.scan = None;
                self.force = true;
            }
            (MissingAction::Cancel, State::Queued) => r.state = found(r),
            // The files are being written: too late.
            (MissingAction::Cancel, State::Downloading(_) | State::Checking) => self.cancel_running(),
            (MissingAction::SwitchOn, State::Off(entry)) => match switch_on(root, &entry) {
                Ok(()) => {
                    r.state = State::Installing;
                    self.changed = true;
                }
                Err(e) => r.state = State::Failed(format!("pod.ini could not be written ({e}). Nothing was changed.")),
            },
            _ => {}
        }
    }

    /// The rows as the lobby shows them (missing-dialog.js `missingStatus`, `actions`).
    pub fn view(&self, t: &dyn Fn(&str, &[String]) -> String) -> Vec<MissingRow> {
        self.rows
            .iter()
            .map(|r| {
                let name = r.item.as_ref().map(|i| i.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&r.missing.name).to_string();
                let say = |tag: &str| t(tag, &[]);
                let size = || size_text(r.item.as_ref().and_then(|i| i.size).unwrap_or(0));
                let page = || r.item.as_ref().and_then(|i| [&i.page, &i.url].into_iter().find(|u| on_mtm2(u)).cloned()).unwrap_or_else(|| SITE.into());
                let (status, actions) = match &r.state {
                    State::Looking => (say("Looking on mtm2.com..."), vec![]),
                    State::Off(_) => (say("You have it, but it is switched off"), vec![MissingAction::SwitchOn]),
                    State::Found(true) => (t("<<1>> - may be a different version", &[size()]), vec![MissingAction::Download]),
                    State::Found(false) => (size(), vec![MissingAction::Download]),
                    State::Nowhere => (say("Not on mtm2.com"), vec![]),
                    State::Cannot(why) => (say(why), vec![MissingAction::Open(page())]),
                    State::Unreachable => (say("Can't reach mtm2.com from here"), vec![MissingAction::Retry, MissingAction::Open(SITE.into())]),
                    State::Taken => (say("You have a different file with that name - use the POD manager"), vec![]),
                    State::Queued => (say("Queued"), vec![MissingAction::Cancel]),
                    State::Downloading(p) => (t("Downloading <<1>>%", &[p.to_string()]), vec![MissingAction::Cancel]),
                    State::Checking => (say("Checking the download"), vec![MissingAction::Cancel]),
                    State::Installing => (say("Installing"), vec![]),
                    State::Failed(m) => (say(m), vec![MissingAction::Retry]),
                };
                MissingRow {
                    key: key_of(&r.missing),
                    name,
                    who: r.missing.who.join(", "),
                    kind: say(if r.missing.kind == Kind::Track { "Track" } else { "Truck" }),
                    status,
                    actions,
                }
            })
            .collect()
    }
}

const SITE: &str = "https://mtm2.com/";

/// Only mtm2.com's own pages are opened from what its catalog says.
fn on_mtm2(url: &str) -> bool {
    url.starts_with(SITE) || url.starts_with("https://www.mtm2.com/")
}

fn key_of(m: &Missing) -> String {
    format!("{}:{}", m.kind.as_str(), m.file)
}

fn found(r: &Row) -> State {
    r.item.as_ref().map_or(State::Looking, |i| State::Found(may_differ(&r.missing, i)))
}

/// Whether an archive's file is the missing one: of a truck's `.TRK` and `.TR2` either counts, as in the catalogue.
fn holds(m: &Missing, file: &str) -> bool {
    m.file == file || (m.kind == Kind::Truck && truck_stem(&m.file) == truck_stem(file))
}

/// The PODs that `pod.ini` leaves out and what they hold, read on a thread of its own (KPodman lite's folders).
fn scan_folder(root: PathBuf, preferences: fn() -> Preferences) -> Receiver<Unlisted> {
    let (tx, rx) = bounded(1);
    let _ = std::thread::Builder::new().name("omc-lobby-pods".into()).spawn(move || {
        let prefs = preferences();
        let listed = read_pod_ini(&crate::kpodman_lite::read_pod_ini_text(&root).unwrap_or_default());
        let list = omc_assets::kpodman_lite::discover(&root, &prefs.extra_pod_folders, prefs.folder_depth, &listed)
            .into_iter()
            // A POD that an install replaced is not offered again.
            .filter(|e| !e.split('/').any(|part| part.eq_ignore_ascii_case(crate::pod_downloads::BACKUP_FOLDER)))
            .filter_map(|e| {
                let c = crate::kpodman_lite::contents(&omc_assets::kpodman_lite::resolve(&root, &e)?)?;
                let files = c.track_titles.iter().chain(&c.truck_titles).map(|f| f.rsplit(['/', '\\']).next().unwrap_or("").to_uppercase()).collect();
                Some((e, files))
            })
            .collect();
        let _ = tx.send(list);
    });
    rx
}

/// What an install of `item` could replace: `pod.ini`'s archives, and the ones in the download folder.
fn names_here(root: &Path, item: &CatalogItem) -> Vec<String> {
    let mut here = read_pod_ini(&crate::kpodman_lite::read_pod_ini_text(root).unwrap_or_default());
    here.extend(item.pods.iter().map(|p| format!("{DOWNLOAD_FOLDER}/{p}")).filter(|p| omc_assets::kpodman_lite::resolve(root, p).is_some()));
    here
}

fn switch_on(root: &Path, entry: &str) -> std::io::Result<()> {
    let _writing = write_lock();
    let entries = read_pod_ini(&crate::kpodman_lite::read_pod_ini_text(root).unwrap_or_default());
    crate::kpodman_lite::save_pod_ini(root, &pod_ini_text(&add_entries(&entries, &[entry.to_string()]))).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::pod::{write_pod1, Pod1Entry};
    use std::sync::Mutex;

    /// The downloads service, answered by the test.
    #[derive(Default)]
    struct Fake {
        asked: Vec<(Kind, bool)>,
        installs: Vec<i64>,
        cancelled: bool,
        events: Vec<Mtm2Event>,
    }
    struct Shared(Arc<Mutex<Fake>>);
    impl Mtm2Host for Shared {
        fn load_catalog(&mut self, kind: Kind, force: bool) {
            self.0.lock().unwrap().asked.push((kind, force));
        }
        fn install(&mut self, item: CatalogItem, _: String) {
            self.0.lock().unwrap().installs.push(item.id);
        }
        fn cancel(&mut self) {
            self.0.lock().unwrap().cancelled = true;
        }
        fn thumb(&mut self, _: &str) {}
        fn poll(&mut self) -> Vec<Mtm2Event> {
            std::mem::take(&mut self.0.lock().unwrap().events)
        }
        fn installed(&self) -> HashMap<(Kind, i64), String> {
            HashMap::new()
        }
    }

    struct Bench {
        m: LobbyMissing,
        fake: Arc<Mutex<Fake>>,
        root: PathBuf,
    }
    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
    impl Bench {
        fn new(name: &str) -> Bench {
            let root = std::env::temp_dir().join(format!("omc-lobby-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("POD.INI"), "1\r\nGAME.POD\r\n").unwrap();
            let fake = Arc::new(Mutex::new(Fake::default()));
            let mut m = LobbyMissing::new(|| unreachable!("the test gives the host"), Preferences::default);
            m.host = Some(Box::new(Shared(fake.clone())));
            Bench { m, fake, root }
        }
        fn frame(&mut self, missing: &[Missing]) -> bool {
            self.m.frame(missing.to_vec(), &self.root)
        }
        /// Frames until the folder's thread has answered.
        fn scanned(&mut self, missing: &[Missing]) {
            for _ in 0..1000 {
                self.frame(missing);
                if matches!(self.m.scan, Some(Scan::Done(_)) | None) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("the folder was not read");
        }
        fn say(&mut self, e: Mtm2Event) {
            self.fake.lock().unwrap().events.push(e);
        }
        fn catalog(&mut self, kind: Kind, items: Vec<CatalogItem>) {
            self.say(Mtm2Event::Catalog { kind, catalog: Arc::new(Catalog { kind: Some(kind), generated: String::new(), items }), stale: false, note: None });
        }
        fn act(&mut self, action: MissingAction) {
            self.m.act("track:BOWL.SIT", &action, &self.root.clone());
        }
        fn state(&self) -> &State {
            &self.m.rows[0].state
        }
    }
    fn bowl() -> Missing {
        Missing { kind: Kind::Track, file: "BOWL.SIT".into(), name: "Bowl".into(), crc: Some(9), who: vec![] }
    }
    fn item(id: i64) -> CatalogItem {
        CatalogItem {
            id, kind: Some(Kind::Track), name: "The Bowl".into(), size: Some(2 << 20), format: "zip".into(), url: "https://mtm2.com/b.zip".into(),
            sha256: "a".repeat(64), pods: vec!["BOWL.POD".into()], files: vec!["BOWL.SIT".into()], podcrc: vec![Some(5)], ..Default::default()
        }
    }

    #[test]
    fn found_downloaded_and_mounted() {
        let mut b = Bench::new("found");
        b.scanned(&[bowl()]);
        assert_eq!(b.fake.lock().unwrap().asked, [(Kind::Track, false)]);
        b.catalog(Kind::Track, vec![item(3)]);
        b.frame(&[bowl()]);
        assert_eq!(*b.state(), State::Found(true), "its checksum is not the host's");
        let row = b.m.view(&|t, a| omc_rules::strings::fill(t, &a.iter().map(String::as_str).collect::<Vec<_>>())).remove(0);
        assert_eq!((row.name.as_str(), row.status.as_str(), row.actions), ("The Bowl", "2.0 MB - may be a different version", vec![MissingAction::Download]));
        b.act(MissingAction::Download);
        b.frame(&[bowl()]);
        assert_eq!(b.fake.lock().unwrap().installs, [3]);
        assert!(b.m.listings.is_empty(), "the catalogs are let go");
        b.say(Mtm2Event::Progress { kind: Kind::Track, id: 3, done: 50, total: 200 });
        b.frame(&[bowl()]);
        assert_eq!(*b.state(), State::Downloading(25));
        b.say(Mtm2Event::Installed { kind: Kind::Track, id: 3, sha256: String::new(), pods: vec![] });
        assert!(b.frame(&[bowl()]), "mount again");
        assert!(!b.frame(&[]));
        assert!(b.m.rows.is_empty());
    }

    #[test]
    fn a_cancelled_download_can_be_asked_again_and_leaving_the_game_stops_it() {
        let mut b = Bench::new("cancel");
        b.scanned(&[bowl()]);
        b.catalog(Kind::Track, vec![item(3)]);
        b.frame(&[bowl()]);
        b.act(MissingAction::Download);
        b.frame(&[bowl()]);
        b.act(MissingAction::Cancel);
        assert!(std::mem::take(&mut b.fake.lock().unwrap().cancelled));
        b.say(Mtm2Event::InstallFailed { kind: Kind::Track, id: 3, message: CANCELLED.into() });
        b.frame(&[bowl()]);
        assert_eq!(*b.state(), State::Found(true));
        b.act(MissingAction::Download);
        b.frame(&[bowl()]);
        b.frame(&[]);
        assert!(b.fake.lock().unwrap().cancelled);
        b.say(Mtm2Event::InstallFailed { kind: Kind::Track, id: 3, message: CANCELLED.into() });
        b.frame(&[]);
        b.frame(&[]);
        assert!(b.m.rows.is_empty() && b.m.running.is_none());
    }

    #[test]
    fn a_pod_name_already_here_is_not_replaced() {
        let mut b = Bench::new("taken");
        std::fs::write(b.root.join("POD.INI"), "1\r\nTracks/bowl.pod\r\n").unwrap();
        b.scanned(&[bowl()]);
        b.catalog(Kind::Track, vec![item(3)]);
        b.frame(&[bowl()]);
        b.act(MissingAction::Download);
        b.frame(&[bowl()]);
        assert_eq!(*b.state(), State::Taken);
        assert!(b.fake.lock().unwrap().installs.is_empty());
    }

    #[test]
    fn a_pod_in_the_folder_but_not_in_pod_ini_is_switched_on() {
        let mut b = Bench::new("off");
        let entries = [Pod1Entry { name: "WORLD\\BOWL.SIT".into(), data: b"x", palette_name: None }];
        std::fs::write(b.root.join("Mine.pod"), write_pod1("", &entries).unwrap()).unwrap();
        b.scanned(&[bowl()]);
        assert_eq!(*b.state(), State::Off("Mine.pod".into()));
        assert!(b.fake.lock().unwrap().asked.is_empty(), "mtm2.com is not asked");
        b.act(MissingAction::SwitchOn);
        assert!(b.frame(&[bowl()]));
        assert_eq!(read_pod_ini(&std::fs::read_to_string(b.root.join("POD.INI")).unwrap()), ["GAME.POD", "Mine.pod"]);
    }

    #[test]
    fn a_catalog_without_files_is_asked_again_and_mtm2_out_of_reach_can_be_retried() {
        let mut b = Bench::new("retry");
        b.scanned(&[bowl()]);
        b.catalog(Kind::Track, vec![CatalogItem { files: vec![], ..item(3) }]);
        b.frame(&[bowl()]);
        assert_eq!(b.fake.lock().unwrap().asked, [(Kind::Track, false), (Kind::Track, true)]);
        b.say(Mtm2Event::CatalogFailed { kind: Kind::Track, message: UNREACHABLE.into() });
        b.frame(&[bowl()]);
        b.say(Mtm2Event::CatalogFailed { kind: Kind::Truck, message: UNREACHABLE.into() });
        b.frame(&[bowl()]);
        assert_eq!(*b.state(), State::Unreachable);
        b.fake.lock().unwrap().asked.clear();
        b.act(MissingAction::Retry);
        b.scanned(&[bowl()]);
        assert_eq!(b.fake.lock().unwrap().asked, [(Kind::Track, true)]);
        b.catalog(Kind::Track, vec![item(4)]);
        b.frame(&[Missing { crc: Some(5), ..bowl() }]);
        assert_eq!(*b.state(), State::Found(false));
    }
}
