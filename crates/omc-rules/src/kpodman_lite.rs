//! Kpodman lite: the game folder's `pod.ini` edited the way KPodman's main window edits it, inside OMC. OMC's own
//! feature, not OpenMTM2's (docs/PARITY.md): a port of KPodman 1.1.1 (`~/dev/KPodman`, by Juan Pablo Utreras
//! "Kmaster", Apache-2.0), its `KPodman.Core` without the parts left out of the lite version (registry info, the POD
//! limit and its presets, keep on top, open/save/launch of other `pod.ini` files, the `monster.ini` editor).
//!
//! The rules here are pure (no IO): what `pod.ini` holds and how it is written (`PodIni/PodIniReader.cs`,
//! `PodIniWriter.cs`, `PodIniText.cs`, `PodListExporter.cs`), the mount list's identity of a path (`PodPathKey.cs`,
//! `Models/PodMountList.cs`), a row's label and its colours (`Pods/PodDisplayNameResolver.cs`,
//! `KPodman.Windows/UI/PodListBox.cs`), conflicts between archives (`Services/PodResourceConflictService.cs`), the
//! system PODs (`Services/SystemPodPolicy.cs`, the stock restore of `MainForm.cs`), saved lists
//! (`Models/SavedPodList.cs`, `SavedLists/SavedPodListService.cs`) and the preferences (`Models/AppPreferences.cs`,
//! `Preferences/PreferencesStore.cs`). `omc-assets` reads the folders and the archives, `omc-ui` draws the windows.
//!
//! Departures from KPodman: the tracks follow OMC's own track list rules (Community Patch 4 2.0.52.4's, as
//! `omc-assets` catalog lists them: every `.SIT`, `.SI2` and `.SI3` its own track, known by its file name with the
//! extension), whatever MONSTER.EXE is installed, and there is no track limit warning. An archive holding files OMC
//! needs to run, that no other mounted archive holds (`crate::mounts::REQUIRED_ROLES`, by content, never by name),
//! cannot be taken out.

use crate::mounts::{missing_roles, needed_archives, pod_file_name, roles_held};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

/// The name every window, file and message uses.
pub const APP_NAME: &str = "Kpodman lite";
/// The KPodman release ported.
pub const KPODMAN_VERSION: &str = "1.1.1";
/// KPodman's credit line.
pub const KPODMAN_CREDIT: &str = "By Juan Pablo Utreras \"Kmaster\"";
/// The sites About Kpodman lite names: OpenMTM2's page first (the user, 2026-12-03), then KPodman's own (its About:
/// "www.mtm2.com").
pub const SITES: [&str; 2] = ["openmtm2.github.io", "www.mtm2.com"];
/// The preferences file in OMC's settings folder.
pub const PREFERENCES_FILE: &str = "kpodman-lite.json";
/// `pod.ini`'s line ending: always CRLF, MTM being a Windows game (`PodIniText.LineSeparator`).
pub const LINE_SEPARATOR: &str = "\r\n";
/// Folder depth meaning "every subfolder" (`AppPreferences.UnlimitedFolderDepth`).
pub const UNLIMITED_FOLDER_DEPTH: i32 = -1;
/// Shown after a `.SI3` track's name (`PodMetadataService.Version6Mark`).
pub const VERSION6_MARK: &str = "v6";
/// Shown after a track whose level carries Community Patch 4 race rules (`PodMetadataService.RaceRulesMark`).
pub const RACE_RULES_MARK: &str = "CP4 rules";
/// Track and truck groups with more names than this collapse to a count (`MaxNamesBeforeCollapsing`).
const MAX_NAMES_BEFORE_COLLAPSING: usize = 3;

/// The key a POD path is compared by: trimmed, forward slashes, lower case (`PodPathKey.Normalize`).
pub fn path_key(path: &str) -> String {
    path.trim().replace('\\', "/").to_lowercase()
}

/// Forward slashes, case kept (`PodPathKey.ToForwardSlashes`).
pub fn forward_slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// Blanks and repeats out, the first spelling kept, trimmed (`SavedPodListService.Dedupe`).
pub fn dedupe<S: AsRef<str>>(entries: &[S]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for e in entries {
        let e = e.as_ref().trim();
        if !e.is_empty() && seen.insert(path_key(e)) {
            out.push(e.to_string());
        }
    }
    out
}

/// Whether `entries` holds `path` (case and slash direction ignored).
pub fn contains(entries: &[String], path: &str) -> bool {
    let key = path_key(path);
    entries.iter().any(|e| path_key(e) == key)
}

/// A path the game can mount: it ends in `.pod`, spaces allowed (`PodDiscoveryService.IsAcceptablePodPath`).
pub fn is_acceptable_pod_path(path: &str) -> bool {
    !path.trim().is_empty() && path.to_lowercase().ends_with(".pod")
}

/// An entry that names a file outside the game folder: `/x`, `\\server\x` or `C:\x`, as an extra POD folder's
/// archives are written.
pub fn is_absolute_entry(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/') || path.starts_with("\\\\") || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

/// The entry for a POD file picked anywhere: relative to the game folder when it is inside it, else absolute, both
/// with forward slashes (`MainForm.MountEntryForPodFile`).
pub fn mount_entry_for(root: &str, file: &str) -> String {
    let root = forward_slashes(root.trim_end_matches(['/', '\\']));
    let file = forward_slashes(file);
    let prefix = format!("{root}/");
    if file.len() > prefix.len() && file[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        return file[prefix.len()..].to_string();
    }
    file
}

/// `pod.ini`'s entries (`PodIniReader.Read`): the first line a count, then one path per line. Blank lines are
/// skipped but use up one of the counted slots; a bad count reads as none; repeats are dropped.
pub fn read_pod_ini(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let lines: &[&str] = if lines.last() == Some(&"") { &lines[..lines.len() - 1] } else { &lines };
    let Some(first) = lines.first() else { return Vec::new() };
    let declared = first.trim().parse::<i64>().map(|n| n.max(0) as usize).unwrap_or(0);
    let count = declared.min(lines.len().saturating_sub(1));
    // The stock file ends with a DOS end-of-file byte: control bytes are trimmed with the spaces.
    let names: Vec<&str> = lines[1..1 + count].iter().map(|l| l.trim_matches(|c: char| c.is_whitespace() || c.is_control())).collect();
    dedupe(&names)
}

/// The text written to `pod.ini` (`PodIniWriter.ToPodIniText`): the real entry count, one entry a line, CRLF.
pub fn pod_ini_text<S: AsRef<str>>(entries: &[S]) -> String {
    let entries = dedupe(entries);
    let mut out = format!("{}{LINE_SEPARATOR}", entries.len());
    for e in &entries {
        out.push_str(e);
        out.push_str(LINE_SEPARATOR);
    }
    out
}

/// Export POD List's text (`PodListExporter.ToText`), under this tool's name. Never written to `pod.ini`.
pub fn export_text<S: AsRef<str>>(entries: &[S]) -> String {
    let entries = dedupe(entries);
    let mut out = format!("# {APP_NAME} mounted POD list{LINE_SEPARATOR}# Count: {}{LINE_SEPARATOR}", entries.len());
    for e in &entries {
        out.push_str(e);
        out.push_str(LINE_SEPARATOR);
    }
    out
}

/// What an archive holds (`PodMetadata`): its tracks' and trucks' names as shown, and the file names (upper case)
/// that conflicts are found by.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PodContents {
    pub tracks: Vec<String>,
    pub trucks: Vec<String>,
    pub track_titles: Vec<String>,
    pub truck_titles: Vec<String>,
    /// The files it holds that the game needs to run (`crate::mounts::is_required_file`), normalised.
    pub required_files: Vec<String>,
}

impl PodContents {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.trucks.is_empty() && self.track_titles.is_empty() && self.truck_titles.is_empty()
    }

    /// Every `.SIT`, `.SI2`, `.SI3` and `.TRK` file name.
    pub fn resource_titles(&self) -> impl Iterator<Item = &String> {
        self.track_titles.iter().chain(&self.truck_titles)
    }
}

/// A track's name with its marks (`MarkedTrackName`): "(v6)" for a `.SI3`, "(CP4 rules)" when the archive holds
/// `WORLD\<level>.CPX` beside `LEVELS\<level>.LVL`.
pub fn marked_track_name(name: &str, si3: bool, race_rules: bool) -> String {
    let marks: Vec<&str> = [(si3, VERSION6_MARK), (race_rules, RACE_RULES_MARK)].iter().filter(|(on, _)| *on).map(|(_, m)| *m).collect();
    if marks.is_empty() {
        name.to_string()
    } else {
        format!("{name} ({})", marks.join(", "))
    }
}

/// The conflicts of a mount list (`ConflictResult`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conflicts {
    by_pod: BTreeMap<String, Vec<String>>,
    /// One entry per clashing file name, sorted.
    pub titles: Vec<String>,
}

impl Conflicts {
    /// The clashing file names one archive brings.
    pub fn for_pod(&self, mount_path: &str) -> &[String] {
        self.by_pod.get(&path_key(mount_path)).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn count(&self) -> usize {
        self.titles.len()
    }

    /// One name a line, for a warning (`WarningText`).
    pub fn warning_text(&self) -> String {
        let mut t = self.titles.clone();
        t.sort();
        t.join("\n")
    }
}

/// The file names two or more archives of `pods` (mount path, contents when it could be read) define
/// (`PodResourceConflictService.Detect`), on OMC's track rules: the file name with its extension is the key, so
/// `FOO.SIT`, `FOO.SI2` and `FOO.SI3` never clash with each other. Repeats inside one archive do not count.
pub fn detect_conflicts(pods: &[(String, Option<&PodContents>)]) -> Conflicts {
    let mut order: Vec<String> = Vec::new();
    let mut pods_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (path, contents) in pods {
        let Some(contents) = contents else { continue };
        if path.trim().is_empty() {
            continue;
        }
        let pod = path_key(path);
        for title in contents.resource_titles() {
            let key = title.trim().to_uppercase();
            if key.is_empty() {
                continue;
            }
            let list = pods_by.entry(key.clone()).or_insert_with(|| {
                order.push(key.clone());
                Vec::new()
            });
            if !list.contains(&pod) {
                list.push(pod.clone());
            }
        }
    }
    let mut by_pod: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut titles = Vec::new();
    for key in order {
        let holders = &pods_by[&key];
        if holders.len() < 2 {
            continue;
        }
        titles.push(key.clone());
        for p in holders {
            by_pod.entry(p.clone()).or_default().push(key.clone());
        }
    }
    for v in by_pod.values_mut() {
        v.sort_by_key(|s| s.to_lowercase());
    }
    titles.sort_by_key(|s| s.to_lowercase());
    Conflicts { by_pod, titles }
}

/// A group of a row's label, which also gives its colour (`PodListBox.MetadataColor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    System,
    Conflict,
    Tracks,
    Trucks,
    Missing,
}

impl Tag {
    /// The colour KPodman draws the group in.
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Tag::System => [80, 150, 95],
            Tag::Tracks => [80, 170, 255],
            Tag::Trucks => [255, 120, 120],
            Tag::Conflict => [220, 150, 45],
            Tag::Missing => [210, 70, 70],
        }
    }

    /// The group's word (singular, plural): the message table's tags.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Tag::System => ("System", "System"),
            Tag::Conflict => ("Conflict", "Conflicts"),
            Tag::Tracks => ("Track", "Tracks"),
            Tag::Trucks => ("Truck", "Trucks"),
            Tag::Missing => ("missing", "missing"),
        }
    }
}

/// One group: its kind and what it lists (empty for System and missing, a count when collapsed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub tag: Tag,
    pub names: Vec<String>,
    /// More names than `MAX_NAMES_BEFORE_COLLAPSING`: only their count is shown.
    pub collapsed: Option<usize>,
}

impl Group {
    /// The group as shown, its word through `word` (`AddGroup`, `AddConflictGroup`).
    pub fn text(&self, word: &dyn Fn(&str) -> String) -> String {
        let (one, many) = self.tag.words();
        match self.tag {
            Tag::System | Tag::Missing => word(one),
            Tag::Conflict => format!("{}: {}", word(if self.names.len() == 1 { one } else { many }), self.names.join(", ")),
            _ => match self.collapsed {
                Some(n) => format!("{}:{n}", word(many)),
                None => format!("{}:{}", word(if self.names.len() == 1 { one } else { many }), self.names.join(", ")),
            },
        }
    }
}

/// A row: the path in bold, then its groups (`PodDisplayNameResolver.DisplayLabel`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub path: String,
    pub groups: Vec<Group>,
}

impl Label {
    /// The whole label, e.g. `truck2.pod [System; Conflict: BIGFOOT.TRK; Trucks:4]`.
    pub fn text_with(&self, word: &dyn Fn(&str) -> String) -> String {
        if self.groups.is_empty() {
            return self.path.clone();
        }
        let groups: Vec<String> = self.groups.iter().map(|g| g.text(word)).collect();
        format!("{} [{}]", self.path, groups.join("; "))
    }

    /// In English.
    pub fn text(&self) -> String {
        self.text_with(&|w| w.to_string())
    }

    pub fn is_missing(&self) -> bool {
        self.groups.iter().any(|g| g.tag == Tag::Missing)
    }
}

fn name_group(tag: Tag, names: &[String]) -> Option<Group> {
    if names.is_empty() {
        return None;
    }
    let collapsed = (names.len() > MAX_NAMES_BEFORE_COLLAPSING).then_some(names.len());
    Some(Group { tag, names: if collapsed.is_some() { Vec::new() } else { names.to_vec() }, collapsed })
}

/// A row's label: System, then conflicts (always in full), then tracks, then trucks. `contents` is `None` for an
/// archive that is not on disk: `[missing]`.
pub fn label(path: &str, contents: Option<&PodContents>, system: bool, conflicts: &[String]) -> Label {
    let Some(contents) = contents else {
        return Label { path: path.to_string(), groups: vec![Group { tag: Tag::Missing, names: Vec::new(), collapsed: None }] };
    };
    let mut groups = Vec::new();
    if system {
        groups.push(Group { tag: Tag::System, names: Vec::new(), collapsed: None });
    }
    if !conflicts.is_empty() {
        groups.push(Group { tag: Tag::Conflict, names: conflicts.to_vec(), collapsed: None });
    }
    groups.extend(name_group(Tag::Tracks, &contents.tracks));
    groups.extend(name_group(Tag::Trucks, &contents.trucks));
    Label { path: path.to_string(), groups }
}

/// The live filter (`ApplyFilter`): the path or the shown label holds the text, case ignored; an empty filter keeps all.
pub fn matches_filter(path: &str, shown: &str, filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || path.to_lowercase().contains(&f) || shown.to_lowercase().contains(&f)
}

/// The files the game needs that an entry's archive holds (`PodContents::required_files`): how the rules below see the
/// archives' content.
pub type RequiredFilesOf<'a> = &'a dyn Fn(&str) -> Vec<String>;

/// Why an archive cannot be taken out of `entries`, if it cannot: without it a role the list meets would go unmet.
pub fn required_reason(path: &str, entries: &[String], files_of: RequiredFilesOf) -> Option<String> {
    let i = entries.iter().position(|e| path_key(e) == path_key(path))?;
    let archives: Vec<Vec<String>> = entries.iter().map(|e| files_of(e)).collect();
    needed_archives(&archives)[i].then(|| format!("{} is needed to run OpenMTM2 and cannot be removed.", pod_file_name(path)))
}

/// The required roles a list's archives do not meet.
pub fn missing_required(entries: &[String], files_of: RequiredFilesOf) -> Vec<&'static str> {
    let names: Vec<String> = entries.iter().flat_map(|e| files_of(e)).collect();
    missing_roles(&names)
}

/// `entries` with `added` appended in their order, repeats and non-POD paths left out (`AddSelectedAvailable`).
pub fn add_entries(entries: &[String], added: &[String]) -> Vec<String> {
    let mut out = entries.to_vec();
    for a in added {
        if is_acceptable_pod_path(a) && !contains(&out, a) {
            out.push(a.trim().to_string());
        }
    }
    out
}

/// `entries` without `removed`, except archives the game would then lack files of, which stay (the first removed one
/// holding a role that went unmet, until none is). Returns the new list and the ones kept.
pub fn remove_entries(entries: &[String], removed: &[String], files_of: RequiredFilesOf) -> (Vec<String>, Vec<String>) {
    let mut kept: Vec<String> = Vec::new();
    let before = missing_required(entries, files_of);
    loop {
        let out: Vec<String> = entries.iter().filter(|e| !contains(removed, e) || contains(&kept, e)).cloned().collect();
        let lost: Vec<&str> = missing_required(&out, files_of).into_iter().filter(|r| !before.contains(r)).collect();
        let back = entries.iter().find(|e| contains(removed, e) && !contains(&kept, e) && roles_held(&files_of(e)).iter().any(|r| lost.contains(r)));
        match back {
            Some(e) => kept.push(e.clone()),
            None => return (out, kept),
        }
    }
}

/// One entry moved a place up (`-1`) or down (`1`) (`MoveMounted`). False when it cannot move.
pub fn move_entry(entries: &mut [String], path: &str, by: i32) -> bool {
    let Some(i) = entries.iter().position(|e| path_key(e) == path_key(path)) else { return false };
    let j = i as i64 + by as i64;
    if j < 0 || j >= entries.len() as i64 {
        return false;
    }
    entries.swap(i, j as usize);
    true
}

/// Sort Mounted PODs (`PodMountList.SortCaseInsensitive`): ordinal on the lower-cased paths.
pub fn sort_entries(entries: &mut [String]) {
    entries.sort_by_key(|e| e.to_lowercase());
}

/// The game the folder is, as far as the system PODs go (`MonsterExeDetector`'s executables).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKind {
    Mtm,
    Evo1,
    Evo2,
    Other,
}

/// The game of a folder from the files in it: the first known executable wins, in KPodman's order.
pub fn detect_game<S: AsRef<str>>(root_files: &[S]) -> GameKind {
    let has = |n: &str| root_files.iter().any(|f| f.as_ref().eq_ignore_ascii_case(n));
    for (exe, kind) in [
        ("monster.exe", GameKind::Mtm),
        ("monsterx.exe", GameKind::Mtm),
        ("TV.EXE", GameKind::Other),
        ("FURY3.EXE", GameKind::Other),
        ("HELLBEND.EXE", GameKind::Other),
        ("cart.exe", GameKind::Other),
        ("nocturne.exe", GameKind::Other),
        ("4x4.exe", GameKind::Evo1),
        ("4x42.exe", GameKind::Evo2),
    ] {
        if has(exe) {
            return kind;
        }
    }
    GameKind::Mtm
}

/// The stock system set of 4x4 Evolution 1 and 2 (`SystemPodPolicy.EvoSystemPodFiles`).
pub const EVO_SYSTEM_POD_FILES: [&str; 7] = ["STARTUP.POD", "AI.POD", "MUSIC.POD", "TRUCK.POD", "driver.pod", "sound.pod", "UI.POD"];
/// `AppPreferences.DefaultMinimalSystemPodFiles`.
pub const DEFAULT_MINIMAL_SYSTEM_POD_FILES: [&str; 7] = ["fixmore4.pod", "startup.pod", "music.pod", "sound.pod", "truck2.pod", "cockpit.pod", "ui.pod"];
/// `AppPreferences.DefaultSystemPodFiles`.
pub const DEFAULT_SYSTEM_POD_FILES: [&str; 13] =
    ["tpark.pod", "alaska.pod", "junk.pod", "crazy98.pod", "snake.pod", "main.pod", "aztec.pod", "outback.pod", "rockqry.pod", "baja.pod", "summit1.pod", "summit2.pod", "summit3.pod"];

/// The system PODs for one game (`SystemPodSet`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemPods {
    pub minimal: Vec<String>,
    pub additional: Vec<String>,
    /// The game's own fixed set (Evo), not the preferences'.
    pub game_defined: bool,
}

impl SystemPods {
    /// Minimal and additional, deduplicated, in mount order.
    pub fn all(&self) -> Vec<String> {
        dedupe(&self.minimal.iter().chain(&self.additional).collect::<Vec<_>>())
    }

    /// Whether a path is one of them, by full path or by file name, so `Fixes/ui.pod` is `ui.pod` (`IsSystemPod`).
    pub fn is_system(&self, path: &str) -> bool {
        let key = path_key(path);
        let name = file_name_key(path);
        self.all().iter().any(|s| path_key(s) == key || file_name_key(s) == name)
    }
}

fn file_name_key(path: &str) -> String {
    let k = path_key(path);
    k.rsplit('/').next().unwrap_or("").to_string()
}

/// `SystemPodPolicy.For`.
pub fn system_pods(game: GameKind, prefs: &Preferences) -> SystemPods {
    match game {
        GameKind::Evo1 | GameKind::Evo2 => {
            SystemPods { minimal: EVO_SYSTEM_POD_FILES.iter().map(|s| s.to_string()).collect(), additional: Vec::new(), game_defined: true }
        }
        _ => SystemPods { minimal: prefs.minimal_system_pod_files.clone(), additional: prefs.system_pod_files.clone(), game_defined: false },
    }
}

/// Where a configured system POD lives (`ResolveConfiguredPodEntry`): as given, else `Fixes/<name>`, `Stock/<name>`,
/// then the bare name; as given when none is there. `exists` says whether a mount path is on disk.
pub fn resolve_configured_entry(entry: &str, exists: &dyn Fn(&str) -> bool) -> String {
    let normalized = forward_slashes(entry.trim());
    if normalized.is_empty() || exists(&normalized) {
        return normalized;
    }
    let name = normalized.rsplit('/').next().unwrap_or(&normalized).to_string();
    for prefix in ["Fixes/", "Stock/", ""] {
        let candidate = format!("{prefix}{name}");
        if exists(&candidate) {
            return candidate;
        }
    }
    normalized
}

/// Restore Stock PODs, or the minimal set (`RestoreStockPods`): the list replaced by the system PODs, each resolved.
pub fn stock_entries(system: &SystemPods, minimal: bool, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let files = if minimal { dedupe(&system.minimal) } else { system.all() };
    dedupe(&files.iter().map(|f| resolve_configured_entry(f, exists)).collect::<Vec<_>>())
}

/// A named list kept in the preferences (`SavedPodList`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedPodList {
    pub id: String,
    pub name: String,
    pub entries: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A list's name when none is given.
pub const UNTITLED_NAME: &str = "Untitled List";

impl SavedPodList {
    /// A new list stamped `now` (ISO 8601), with an id none of `existing` has.
    pub fn create(name: &str, entries: &[String], now: &str, existing: &[SavedPodList]) -> SavedPodList {
        let name = if name.trim().is_empty() { UNTITLED_NAME.to_string() } else { name.trim().to_string() };
        let mut n = existing.len() + 1;
        let stamp: String = now.chars().filter(char::is_ascii_digit).collect();
        let id = loop {
            let id = format!("kpl-{stamp}-{n}");
            if !existing.iter().any(|l| l.id == id) {
                break id;
            }
            n += 1;
        };
        SavedPodList { id, name, entries: dedupe(entries), created_at: now.into(), updated_at: now.into() }
    }

    pub fn with_name(&self, name: &str, now: &str) -> SavedPodList {
        let name = if name.trim().is_empty() { UNTITLED_NAME.to_string() } else { name.trim().to_string() };
        SavedPodList { name, updated_at: now.into(), ..self.clone() }
    }

    pub fn with_entries(&self, entries: &[String], now: &str) -> SavedPodList {
        SavedPodList { entries: dedupe(entries), updated_at: now.into(), ..self.clone() }
    }
}

/// Import pod.ini... (`SavedPodListService.ImportPodIni`): a list from any `pod.ini`, named after its file without
/// `.ini`. Read whole: nothing is cut to a limit.
pub fn import_pod_ini(text: &str, file_name: &str, now: &str, existing: &[SavedPodList]) -> SavedPodList {
    let stem = if file_name.to_lowercase().ends_with(".ini") { &file_name[..file_name.len() - 4] } else { file_name };
    let name = if stem.trim().is_empty() { "Imported pod.ini" } else { stem };
    SavedPodList::create(name, &read_pod_ini(text), now, existing)
}

/// The entries of a list found and not found (`SavedPodListService.Validate`): an entry is found when the windows
/// know it (`known`, case and slashes ignored) or `exists` says it is on disk.
pub fn validate(entries: &[String], known: &[String], exists: &dyn Fn(&str) -> bool) -> (Vec<String>, Vec<String>) {
    let known: HashSet<String> = known.iter().map(|k| path_key(k)).collect();
    let (mut found, mut missing) = (Vec::new(), Vec::new());
    for e in dedupe(entries) {
        if known.contains(&path_key(&e)) || exists(&e) {
            found.push(e);
        } else {
            missing.push(e);
        }
    }
    (found, missing)
}

/// Use This List's mount order (`EntriesForUse`): the minimal system PODs first when asked, then the list.
pub fn entries_for_use(existing: &[String], minimal_resolved: &[String], include_minimal: bool) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    if include_minimal {
        all.extend(minimal_resolved.iter().cloned());
    }
    all.extend(existing.iter().cloned());
    dedupe(&all)
}

/// The preferences (`AppPreferences`) without the POD limit, keep on top and the view mode, which the lite version
/// leaves out. Stored as KPodman's JSON keys, so KPodman's `preferences.json` imports as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub extra_pod_folders: Vec<String>,
    pub folder_depth: i32,
    pub sort_mounted_pods: bool,
    pub minimal_system_pod_files: Vec<String>,
    pub system_pod_files: Vec<String>,
    pub include_minimal_system_pods_on_use: bool,
    pub saved_pod_lists: Vec<SavedPodList>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            extra_pod_folders: Vec::new(),
            folder_depth: UNLIMITED_FOLDER_DEPTH,
            sort_mounted_pods: false,
            minimal_system_pod_files: DEFAULT_MINIMAL_SYSTEM_POD_FILES.iter().map(|s| s.to_string()).collect(),
            system_pod_files: DEFAULT_SYSTEM_POD_FILES.iter().map(|s| s.to_string()).collect(),
            include_minimal_system_pods_on_use: true,
            saved_pod_lists: Vec::new(),
        }
    }
}

/// POD file names trimmed, forward slashes, repeats out (case ignored), the first spelling kept (`SanitizePodFiles`).
pub fn sanitize_pod_files<S: AsRef<str>>(files: &[S]) -> Vec<String> {
    let mut seen = HashSet::new();
    files
        .iter()
        .map(|f| forward_slashes(f.as_ref().trim()))
        .filter(|f| !f.is_empty() && seen.insert(f.to_lowercase()))
        .collect()
}

/// Extra folders trimmed, without a trailing separator, repeats out (`SanitizeFolders`; the host makes them absolute).
pub fn sanitize_folders<S: AsRef<str>>(folders: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in folders {
        let f = f.as_ref().trim();
        let trimmed = f.trim_end_matches(['/', '\\']);
        let f = if trimmed.is_empty() || trimmed.ends_with(':') { f } else { trimmed };
        if !f.is_empty() && !out.iter().any(|o| o == f) {
            out.push(f.to_string());
        }
    }
    out
}

fn string_list(doc: &Map<String, Value>, key: &str) -> Option<Vec<String>> {
    doc.get(key)?.as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
}

/// The preferences from their JSON (`PreferencesStore.Parse`): KPodman's file or this tool's. Anything malformed
/// reads as the defaults; a missing system list is the default one, an empty one stays empty, and a file from
/// before the minimal list existed has its single `systemPodFiles` taken as the minimal list.
pub fn parse_preferences(json_text: &str) -> Preferences {
    let d = Preferences::default();
    let Ok(Value::Object(doc)) = serde_json::from_str::<Value>(json_text) else { return d };
    let minimal_key = string_list(&doc, "minimalSystemPodFiles");
    let system_key = string_list(&doc, "systemPodFiles");
    let (minimal, system) = match (minimal_key, system_key) {
        (Some(m), s) => (m, s.unwrap_or(d.system_pod_files.clone())),
        (None, Some(s)) => (s, d.system_pod_files.clone()),
        (None, None) => (d.minimal_system_pod_files.clone(), d.system_pod_files.clone()),
    };
    let lists = doc.get("savedPodLists").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut saved: Vec<SavedPodList> = Vec::new();
    for l in lists.iter().filter_map(Value::as_object) {
        let s = |k: &str| l.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let entries = string_list(l, "entries").unwrap_or_default();
        let mut list = SavedPodList {
            id: s("id"),
            name: if s("name").trim().is_empty() { UNTITLED_NAME.into() } else { s("name").trim().to_string() },
            entries: entries.into_iter().filter(|e| !e.trim().is_empty()).collect(),
            created_at: s("createdAt"),
            updated_at: s("updatedAt"),
        };
        // An id is made for a list that has none (or one taken).
        if list.id.trim().is_empty() || saved.iter().any(|o| o.id == list.id) {
            list.id = SavedPodList::create("x", &[], &list.created_at, &saved).id;
        }
        saved.push(list);
    }
    Preferences {
        extra_pod_folders: sanitize_folders(&string_list(&doc, "extraPodFolders").unwrap_or_default()),
        folder_depth: doc.get("folderDepth").and_then(Value::as_i64).map(|n| n.clamp(-1, i32::MAX as i64) as i32).unwrap_or(d.folder_depth),
        sort_mounted_pods: doc.get("sortMountedPods").and_then(Value::as_bool).unwrap_or(d.sort_mounted_pods),
        minimal_system_pod_files: sanitize_pod_files(&minimal),
        system_pod_files: sanitize_pod_files(&system),
        include_minimal_system_pods_on_use: doc.get("includeMinimalSystemPodsOnUse").and_then(Value::as_bool).unwrap_or(d.include_minimal_system_pods_on_use),
        saved_pod_lists: saved,
    }
}

/// The preferences as stored (`PreferencesStore.ToJson`'s keys, the left-out ones dropped).
pub fn preferences_json(p: &Preferences) -> String {
    let lists: Vec<Value> = p
        .saved_pod_lists
        .iter()
        .map(|l| json!({ "id": l.id, "name": l.name, "entries": l.entries, "createdAt": l.created_at, "updatedAt": l.updated_at }))
        .collect();
    let v = json!({
        "extraPodFolders": p.extra_pod_folders,
        "folderDepth": p.folder_depth,
        "sortMountedPods": p.sort_mounted_pods,
        "minimalSystemPodFiles": p.minimal_system_pod_files,
        "systemPodFiles": p.system_pod_files,
        "includeMinimalSystemPodsOnUse": p.include_minimal_system_pods_on_use,
        "savedPodLists": lists,
    });
    let mut s = serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into());
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    // KPodman.Tests PodIni/PodIniReaderTests.cs.
    #[test]
    fn pod_ini_reads_as_kpodman_reads_it() {
        assert_eq!(read_pod_ini("3\r\na.pod\r\nb.pod\r\nc.pod\r\n"), ["a.pod", "b.pod", "c.pod"]);
        assert_eq!(read_pod_ini("1\r\na.pod\r\nb.pod\r\n"), ["a.pod"]);
        assert_eq!(read_pod_ini("9\r\na.pod\r\nb.pod\r\n"), ["a.pod", "b.pod"]);
        assert!(read_pod_ini("bad\r\na.pod\r\n").is_empty());
        assert_eq!(read_pod_ini("3\r\na.pod\r\n\r\nb.pod\r\nc.pod\r\n"), ["a.pod", "b.pod"]);
        assert_eq!(read_pod_ini("3\r\n  a.pod  \r\nA.POD\r\nb.pod\r\n"), ["a.pod", "b.pod"]);
        assert_eq!(read_pod_ini("2\na.pod\nb.pod\n"), ["a.pod", "b.pod"]);
        assert!(read_pod_ini("").is_empty());
        assert_eq!(read_pod_ini("1\r\nmy pods/a b.pod\r\n"), ["my pods/a b.pod"]);
        assert_eq!(read_pod_ini("2\r\na.pod\r\nb.pod\x1a"), ["a.pod", "b.pod"]);
    }

    // PodIniWriterTests.cs: count, CRLF, no BOM, the real count, the round trip.
    #[test]
    fn pod_ini_writes_count_and_crlf_and_round_trips() {
        assert_eq!(pod_ini_text(&["a.pod", "b.pod"]), "2\r\na.pod\r\nb.pod\r\n");
        assert_eq!(pod_ini_text(&["a.pod", "A.POD"]), "1\r\na.pod\r\n");
        assert_eq!(pod_ini_text::<&str>(&[]), "0\r\n");
        assert!(pod_ini_text(&["a.pod"]).starts_with('1'));
        let list = s(&["Fixes/startup.pod", "Stock/main.pod", "custom.pod", "/Users/x/My Pods/extra.pod", "C:/Games/b.pod"]);
        assert_eq!(read_pod_ini(&pod_ini_text(&list)), list);
    }

    // PodListExporterTests.cs, under this tool's name.
    #[test]
    fn the_export_has_a_header_and_the_count() {
        assert_eq!(export_text(&["a.pod", "b.pod"]), "# Kpodman lite mounted POD list\r\n# Count: 2\r\na.pod\r\nb.pod\r\n");
    }

    // PodMountListTests.cs and SavedPodListServiceTests.cs `Dedupe`.
    #[test]
    fn paths_compare_without_case_or_slash_direction() {
        assert_eq!(dedupe(&["Fixes/startup.pod", "FIXES/STARTUP.POD", "Fixes\\startup.pod", "  Fixes/startup.pod  ", "", "  "]), ["Fixes/startup.pod"]);
        assert!(contains(&s(&["Fixes/startup.pod"]), "FIXES\\STARTUP.POD"));
        assert!(is_acceptable_pod_path("bad name.pod") && is_acceptable_pod_path("X.POD"));
        assert!(!is_acceptable_pod_path("a.zip") && !is_acceptable_pod_path(" "));
    }

    #[test]
    fn entries_for_files_inside_the_root_are_relative() {
        assert_eq!(mount_entry_for("/games/mtm2", "/games/mtm2/Tracks/a.pod"), "Tracks/a.pod");
        assert_eq!(mount_entry_for("/games/mtm2/", "/GAMES/MTM2/b.pod"), "b.pod");
        assert_eq!(mount_entry_for("/games/mtm2", "/elsewhere/c.pod"), "/elsewhere/c.pod");
        assert_eq!(mount_entry_for("C:\\Games\\MTM2", "C:\\Games\\MTM2\\x\\d.pod"), "x/d.pod");
        assert_eq!(mount_entry_for("C:\\Games\\MTM2", "D:\\e.pod"), "D:/e.pod");
        assert!(is_absolute_entry("/x/a.pod") && is_absolute_entry("C:/a.pod") && is_absolute_entry("c:\\a.pod") && is_absolute_entry("\\\\srv\\a.pod"));
        assert!(!is_absolute_entry("Fixes/a.pod") && !is_absolute_entry("\\system\\a.pod"));
    }

    fn contents(tracks: &[&str], trucks: &[&str]) -> PodContents {
        PodContents { tracks: s(tracks), trucks: s(trucks), ..Default::default() }
    }

    // Pods/PodDisplayNameResolverTests.cs.
    #[test]
    fn labels_as_kpodman_writes_them() {
        assert_eq!(label("Laguna.pod", Some(&contents(&["Laguna Seca"], &[])), false, &[]).text(), "Laguna.pod [Track:Laguna Seca]");
        assert_eq!(label("Arena.pod", Some(&contents(&[], &["Bigfoot 15", "Carolina Crusher HD"])), false, &[]).text(), "Arena.pod [Trucks:Bigfoot 15, Carolina Crusher HD]");
        assert_eq!(label("Three.pod", Some(&contents(&["A", "B", "C"], &[])), false, &[]).text(), "Three.pod [Tracks:A, B, C]");
        assert_eq!(label("Tracks9.pod", Some(&contents(&["A", "B", "C", "D"], &[])), false, &[]).text(), "Tracks9.pod [Tracks:4]");
        assert_eq!(label("Mixed.pod", Some(&contents(&["Miami"], &["Bigfoot"])), false, &[]).text(), "Mixed.pod [Track:Miami; Truck:Bigfoot]");
        assert_eq!(label("Plain.pod", Some(&PodContents::default()), false, &[]).text(), "Plain.pod");
        assert_eq!(label("truck2.pod", Some(&contents(&[], &["A", "B", "C", "D"])), true, &[]).text(), "truck2.pod [System; Trucks:4]");
        assert_eq!(label("startup.pod", Some(&PodContents::default()), true, &[]).text(), "startup.pod [System]");
        assert_eq!(label("Track.pod", Some(&contents(&["Demo Track"], &[])), false, &s(&["DEMO.SIT"])).text(), "Track.pod [Conflict: DEMO.SIT; Track:Demo Track]");
        assert_eq!(
            label("Mixed.pod", Some(&contents(&["A", "B", "C", "D", "E"], &[])), false, &s(&["A.SIT", "B.SIT", "C.TRK", "D.TRK"])).text(),
            "Mixed.pod [Conflicts: A.SIT, B.SIT, C.TRK, D.TRK; Tracks:5]"
        );
        assert_eq!(label("truck2.pod", Some(&contents(&[], &["A", "B", "C", "D"])), true, &s(&["BIGFOOT.TRK"])).text(), "truck2.pod [System; Conflict: BIGFOOT.TRK; Trucks:4]");
        let gone = label("Missing1.pod", None, true, &[]);
        assert_eq!(gone.text(), "Missing1.pod [missing]");
        assert!(gone.is_missing());
        assert_eq!(gone.groups[0].tag.rgb(), [210, 70, 70]);
        assert_eq!(marked_track_name("Big", true, true), "Big (v6, CP4 rules)");
        assert_eq!(marked_track_name("Big", false, true), "Big (CP4 rules)");
        assert_eq!(marked_track_name("Big", false, false), "Big");
        // The words through the table.
        let es = |w: &str| if w == "Track" { "Pista".to_string() } else { w.to_string() };
        assert_eq!(label("a.pod", Some(&contents(&["Miami"], &[])), false, &[]).text_with(&es), "a.pod [Pista:Miami]");
    }

    fn titled(tracks: &[&str], trucks: &[&str]) -> PodContents {
        PodContents { track_titles: s(tracks), truck_titles: s(trucks), ..Default::default() }
    }

    // Services/PodResourceConflictServiceTests.cs, the Community Patch 4 cases (OMC's track rules).
    #[test]
    fn conflicts_on_omc_track_rules() {
        let one = titled(&["DEMO.SIT"], &[]);
        let two = titled(&["demo.sit"], &[]);
        let r = detect_conflicts(&[("one.pod".into(), Some(&one)), ("Stock\\Two.pod".into(), Some(&two))]);
        assert_eq!(r.for_pod("one.pod"), ["DEMO.SIT"]);
        assert_eq!(r.for_pod("STOCK/TWO.POD"), ["DEMO.SIT"]);
        assert_eq!(r.count(), 1);
        // A .SIT and a .TRK of one stem, and the three track spellings of one stem, never clash.
        let trk = titled(&[], &["DEMO.TRK"]);
        assert_eq!(detect_conflicts(&[("one.pod".into(), Some(&one)), ("t.pod".into(), Some(&trk))]).count(), 0);
        let si2 = titled(&["DEMO.SI2"], &[]);
        let si3 = titled(&["DEMO.SI3"], &[]);
        assert_eq!(detect_conflicts(&[("a".into(), Some(&one)), ("b".into(), Some(&si2)), ("c".into(), Some(&si3))]).count(), 0);
        let si3b = titled(&["DEMO.SI3"], &[]);
        assert_eq!(detect_conflicts(&[("a".into(), Some(&si3)), ("b".into(), Some(&si3b))]).titles, ["DEMO.SI3"]);
        // Repeats inside one archive, and an archive both spellings of one stem, do not count.
        let dual = titled(&["DEMO.SIT", "DEMO.SIT", "DEMO.SI2"], &[]);
        assert_eq!(detect_conflicts(&[("dual.pod".into(), Some(&dual))]).count(), 0);
        // Every clashing name of an archive, sorted; one a line for the warning.
        let a = titled(&["B.SIT", "A.SIT"], &["C.TRK"]);
        let b = titled(&["A.SIT", "B.SIT"], &["C.TRK"]);
        let r = detect_conflicts(&[("one.pod".into(), Some(&a)), ("two.pod".into(), Some(&b))]);
        assert_eq!(r.for_pod("one.pod"), ["A.SIT", "B.SIT", "C.TRK"]);
        assert_eq!(r.warning_text(), "A.SIT\nB.SIT\nC.TRK");
        // Nothing mounted, or a missing archive: none.
        assert_eq!(detect_conflicts(&[]).count(), 0);
        assert_eq!(detect_conflicts(&[("one.pod".into(), Some(&one)), ("gone.pod".into(), None)]).count(), 0);
        assert!(detect_conflicts(&[]).for_pod("anything.pod").is_empty());
    }

    #[test]
    fn required_archives_stay_when_removed() {
        // By content: the startup files in "Fixes/base.pod", the rest merged in "ALL.POD", whatever their names.
        let files_of = |p: &str| -> Vec<String> {
            match path_key(p).as_str() {
                k if k.ends_with("base.pod") => s(&["DATA/SUN.TXT", "MODELS/GARAGE.BIN"]),
                k if k.ends_with("all.pod") => s(&["SOUND/ACCEL3B.WAV", "TRUCK/X.TRK", "MODELS/AXLE3.BIN"]),
                _ => Vec::new(),
            }
        };
        let list = s(&["Fixes/base.pod", "tpark.pod", "ALL.POD"]);
        let (out, kept) = remove_entries(&list, &s(&["FIXES\\BASE.POD", "tpark.pod", "all.pod"]), &files_of);
        assert_eq!(out, ["Fixes/base.pod", "ALL.POD"]);
        assert_eq!(kept, ["Fixes/base.pod", "ALL.POD"]);
        assert!(required_reason("Fixes/base.pod", &list, &files_of).unwrap().contains("BASE.POD"));
        assert!(required_reason("tpark.pod", &list, &files_of).is_none());
        assert_eq!(missing_required(&s(&["Fixes/base.pod", "tpark.pod"]), &files_of), ["Sound", "Trucks"]);
        // Only roles the list met are kept: without the startup files, the rest still stays.
        let (out, kept) = remove_entries(&s(&["tpark.pod", "ALL.POD"]), &s(&["all.pod", "tpark.pod"]), &files_of);
        assert_eq!((out, kept), (s(&["ALL.POD"]), s(&["ALL.POD"])));
    }

    #[test]
    fn adding_moving_and_sorting() {
        let mut list = add_entries(&s(&["a.pod"]), &s(&["B.pod", "A.POD", "c.zip", "c.pod"]));
        assert_eq!(list, ["a.pod", "B.pod", "c.pod"]);
        assert!(move_entry(&mut list, "c.pod", -1));
        assert_eq!(list, ["a.pod", "c.pod", "B.pod"]);
        assert!(!move_entry(&mut list, "a.pod", -1));
        assert!(!move_entry(&mut list, "B.pod", 1));
        sort_entries(&mut list);
        assert_eq!(list, ["a.pod", "B.pod", "c.pod"]);
        assert!(matches_filter("Tracks/a.pod", "Tracks/a.pod [Track:Miami]", "miami"));
        assert!(matches_filter("Tracks/a.pod", "", "  "));
        assert!(!matches_filter("Tracks/a.pod", "Tracks/a.pod", "trucks"));
    }

    // Services/SystemPodPolicyTests.cs and the stock restore.
    #[test]
    fn system_pods_by_game_and_the_stock_restore() {
        assert_eq!(detect_game(&["4x4.exe"]), GameKind::Evo1);
        assert_eq!(detect_game(&["4X42.EXE"]), GameKind::Evo2);
        assert_eq!(detect_game(&["MONSTER.EXE", "4x4.exe"]), GameKind::Mtm);
        let evo = system_pods(GameKind::Evo2, &Preferences::default());
        assert!(evo.game_defined && evo.additional.is_empty());
        assert_eq!(evo.all(), EVO_SYSTEM_POD_FILES);
        let prefs = Preferences { minimal_system_pod_files: s(&["boot.pod"]), system_pod_files: s(&["content.pod"]), ..Default::default() };
        let mtm = system_pods(GameKind::Mtm, &prefs);
        assert!(!mtm.game_defined);
        assert_eq!(mtm.all(), ["boot.pod", "content.pod"]);
        assert!(mtm.is_system("Fixes/BOOT.POD") && !mtm.is_system("other.pod"));
        let on_disk = |p: &str| p == "Fixes/boot.pod" || p == "Stock/content.pod";
        assert_eq!(stock_entries(&mtm, false, &on_disk), ["Fixes/boot.pod", "Stock/content.pod"]);
        assert_eq!(stock_entries(&mtm, true, &on_disk), ["Fixes/boot.pod"]);
        assert_eq!(resolve_configured_entry("x/none.pod", &on_disk), "x/none.pod");
    }

    // SavedLists/SavedPodListServiceTests.cs.
    #[test]
    fn saved_lists_import_validate_and_use() {
        let l = import_pod_ini("3\r\ntracks/a.pod\r\nTRACKS\\A.POD\r\ntrucks/b.pod\r\n", "Adoob.INI", "2026-12-03T00:00:00.000Z", &[]);
        assert_eq!(l.name, "Adoob");
        assert_eq!(l.entries, ["tracks/a.pod", "trucks/b.pod"]);
        let many: Vec<String> = (0..150).map(|i| format!("p{i}.pod")).collect();
        assert_eq!(import_pod_ini(&pod_ini_text(&many), "x.ini", "now", &[]).entries.len(), 150);
        let l2 = SavedPodList::create(" ", &[], "2026", std::slice::from_ref(&l));
        assert_eq!(l2.name, UNTITLED_NAME);
        assert_ne!(l2.id, l.id);
        let exists = |p: &str| p == "existing.pod" || p == "real.pod";
        let (found, missing) = validate(&s(&["known.pod", "existing.pod", "missing.pod"]), &s(&["KNOWN.POD"]), &exists);
        assert_eq!(found, ["known.pod", "existing.pod"]);
        assert_eq!(missing, ["missing.pod"]);
        let (found, missing) = validate(&s(&["real.pod", "fake.pod"]), &[], &exists);
        assert_eq!((found, missing), (s(&["real.pod"]), s(&["fake.pod"])));
        assert_eq!(entries_for_use(&s(&["a.pod", "Fixes/ui.pod"]), &s(&["Fixes/ui.pod", "startup.pod"]), true), ["Fixes/ui.pod", "startup.pod", "a.pod"]);
        assert_eq!(entries_for_use(&s(&["a.pod"]), &s(&["startup.pod"]), false), ["a.pod"]);
    }

    // Preferences/PreferencesStoreTests.cs: KPodman's file imports, the lite keys round trip.
    #[test]
    fn preferences_read_kpodman_and_round_trip() {
        let kpodman = r#"{
          "podLimit": 499, "extraPodFolders": ["C:\\Pods\\", "C:\\Pods"], "folderDepth": 2, "sortMountedPods": true,
          "keepWindowOnTop": true, "viewMode": "dualList", "minimalSystemPodFiles": ["Fixes\\ui.pod", "FIXES/UI.POD", "ui.pod"],
          "systemPodFiles": [], "includeMinimalSystemPodsOnUse": false,
          "savedPodLists": [{"id": "abc", "name": "Mine", "entries": ["a.pod"], "createdAt": "t0", "updatedAt": "t1"}]
        }"#;
        let p = parse_preferences(kpodman);
        assert_eq!(p.extra_pod_folders, ["C:\\Pods"]);
        assert_eq!(p.folder_depth, 2);
        assert!(p.sort_mounted_pods && !p.include_minimal_system_pods_on_use);
        assert_eq!(p.minimal_system_pod_files, ["Fixes/ui.pod", "ui.pod"]);
        assert!(p.system_pod_files.is_empty());
        assert_eq!(p.saved_pod_lists[0].name, "Mine");
        assert_eq!(parse_preferences(&preferences_json(&p)), p);
        let json = preferences_json(&p);
        assert!(!json.contains("podLimit") && !json.contains("keepWindowOnTop"));
        // Malformed reads as the defaults; the older single list is the minimal one.
        assert_eq!(parse_preferences("not json"), Preferences::default());
        let old = parse_preferences(r#"{"systemPodFiles": ["boot.pod"]}"#);
        assert_eq!(old.minimal_system_pod_files, ["boot.pod"]);
        assert_eq!(old.system_pod_files, Preferences::default().system_pod_files);
        assert_eq!(parse_preferences("{}").folder_depth, UNLIMITED_FOLDER_DEPTH);
    }
}
