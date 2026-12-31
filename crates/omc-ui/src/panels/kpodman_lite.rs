//! Kpodman lite, opened from the POD manager: the game folder's `pod.ini` edited as KPodman 1.1.1's main window edits
//! it (`~/dev/KPodman`, `KPodman.Windows/UI/MainForm.cs`, `PodListBox.cs`, `PodListManagerForm.cs`,
//! `PreferencesForm.cs`, `AboutForm.cs`; by Juan Pablo Utreras "Kmaster", Apache-2.0). OMC's own feature, not
//! OpenMTM2's (docs/PARITY.md).
//!
//! Mounted PODs (pod.ini order) on the left, the PODs found under the game folder and the extra POD folders on the
//! right. Nothing is written until the window is left: then "Save changes to pod.ini?" (Save keeps the old file as
//! `pod.ini.bak`, writes the new one in KPodman's format and mounts the archives again as Reload POD.INI does; Don't
//! save drops the changes; Cancel stays). The archives OMC needs to run cannot be taken out.
//!
//! Left out of the lite version: registry info, the POD limit and its presets, keep on top, the main window's Add...,
//! opening the game folder or other `pod.ini` files, Save, Save as, Save and launch, Save and exit, and the
//! `monster.ini` editor. The rules are `omc_rules::kpodman_lite`'s; the disk is the app's (`KpodmanHost`).

use super::widgets::Tr;
use super::{PanelAction, PanelHost};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, Context, Id, Ui};
use omc_rules::kpodman_lite::{
    add_entries, contains, dedupe, detect_conflicts, detect_game, entries_for_use, export_text,
    import_pod_ini, label, matches_filter, missing_required, mount_entry_for, move_entry, path_key,
    pod_ini_text, read_pod_ini, remove_entries, sanitize_folders, sanitize_pod_files, sort_entries,
    stock_entries, system_pods, validate, Conflicts, GameKind, Label, PodContents, Preferences,
    SavedPodList, SystemPods, APP_NAME, KPODMAN_CREDIT, KPODMAN_VERSION, UNLIMITED_FOLDER_DEPTH,
};
use omc_rules::mounts::Mounts;
use omc_rules::strings::Strings;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What Kpodman lite asks of the machine.
pub trait KpodmanHost {
    /// The folder's `pod.ini` text; `None` when it has none.
    fn kl_read_pod_ini(&mut self, root: &Path) -> Result<Option<String>, String>;
    /// Keep the folder's `pod.ini` as `pod.ini.bak`, then write `text` as `pod.ini`. Returns the backup made, if any.
    fn kl_save_pod_ini(&mut self, root: &Path, text: &str) -> Result<Option<PathBuf>, String>;
    /// The PODs under `root` and the extra folders, by the preferences' depth, not in `mounted`.
    fn kl_discover(&mut self, root: &Path, prefs: &Preferences, mounted: &[String]) -> Vec<String>;
    /// What the archive an entry names holds; `None` when it is not on disk.
    fn kl_contents(&mut self, root: &Path, entry: &str) -> Option<PodContents>;
    /// Whether the archive an entry names is on disk.
    fn kl_exists(&self, root: &Path, entry: &str) -> bool;
    /// The names of the files in `root`.
    fn kl_root_files(&mut self, root: &Path) -> Vec<String>;
    /// The stored preferences, KPodman's imported on the first run. The second value says where from, when imported.
    fn kl_load_preferences(&mut self) -> (Preferences, Option<String>);
    fn kl_save_preferences(&mut self, prefs: &Preferences) -> Result<(), String>;
    fn kl_read_text(&mut self, path: &Path) -> Result<String, String>;
    fn kl_write_text(&mut self, path: &Path, text: &str) -> Result<(), String>;
    /// A folder made absolute.
    fn kl_absolute(&mut self, folder: &Path) -> String;
    /// Now, ISO 8601.
    fn kl_now(&self) -> String;
}

/// One row: its path, its label, whether OMC needs it (in the mounted list: it holds files the game needs that no
/// other mounted archive holds, `omc_rules::mounts::needed_archives`).
#[derive(Debug, Clone)]
struct Row {
    path: String,
    label: Label,
    needed: bool,
}

/// A list's selection: the selected paths' keys and the row the last click was on.
#[derive(Debug, Clone, Default)]
struct Sel {
    keys: Vec<String>,
    anchor: Option<usize>,
}

impl Sel {
    fn has(&self, path: &str) -> bool {
        self.keys.contains(&path_key(path))
    }
    fn paths(&self, rows: &[Row]) -> Vec<String> {
        rows.iter().filter(|r| self.has(&r.path)).map(|r| r.path.clone()).collect()
    }
}

/// What a dialog over the window is for.
#[derive(Debug, Clone)]
enum Dialog {
    /// Leaving with changes.
    SavePrompt,
    /// A message; the window closes after it when `close`.
    Info { text: String, close: bool },
    /// A name to type: for a new list, a rename or an imported `pod.ini`.
    Prompt { title: String, text: String, purpose: Purpose },
    /// Delete the selected saved list?
    ConfirmDelete(String),
    About,
}

#[derive(Debug, Clone)]
enum Purpose {
    New,
    Rename(String),
    Import(Box<SavedPodList>),
}

/// The POD List Manager's state (`PodListManagerForm`).
#[derive(Default)]
struct Lists {
    open: bool,
    selected: Option<String>,
    editor: Vec<String>,
    editor_rows: Vec<Row>,
    available_rows: Vec<Row>,
    editor_sel: Sel,
    available_sel: Sel,
    editor_filter: String,
    available_filter: String,
    status: String,
}

/// The Preferences dialog's draft (`PreferencesForm`).
struct PrefsDraft {
    prefs: Preferences,
    minimal: String,
    additional: String,
    folder_sel: Option<usize>,
}

#[derive(Default)]
pub struct KpodmanLite {
    open: bool,
    root: PathBuf,
    mounts: Mounts,
    game: Option<GameKind>,
    prefs: Preferences,
    /// `pod.ini`'s entries as read: the window has changes when `mounted` differs.
    saved: Vec<String>,
    mounted: Vec<String>,
    available: Vec<String>,
    contents: HashMap<String, Option<PodContents>>,
    conflicts: Conflicts,
    mounted_rows: Vec<Row>,
    available_rows: Vec<Row>,
    mounted_sel: Sel,
    available_sel: Sel,
    mounted_filter: String,
    available_filter: String,
    status: String,
    dialog: Option<Dialog>,
    lists: Lists,
    prefs_draft: Option<PrefsDraft>,
    out: Vec<PanelAction>,
}

impl KpodmanLite {
    pub fn new() -> KpodmanLite {
        KpodmanLite::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the mounted list differs from `pod.ini`.
    pub fn has_changes(&self) -> bool {
        self.mounted != self.saved
    }

    /// The mounted entries as they stand.
    pub fn mounted(&self) -> &[String] {
        &self.mounted
    }

    /// Open on the game folder `mounts` names (the POD manager's).
    pub fn open(&mut self, mounts: &Mounts, strings: &Strings, host: &mut dyn PanelHost) {
        let t = Tr(strings);
        *self = KpodmanLite { open: true, mounts: mounts.clone(), ..KpodmanLite::default() };
        self.root = PathBuf::from(mounts.folder.clone().unwrap_or_default());
        let Some(kl) = host.kpodman() else {
            self.status = t.s("Kpodman lite is not available here.");
            return;
        };
        let (prefs, imported) = kl.kl_load_preferences();
        self.prefs = prefs;
        self.game = Some(detect_game(&kl.kl_root_files(&self.root)));
        match kl.kl_read_pod_ini(&self.root) {
            Ok(Some(text)) => {
                self.saved = read_pod_ini(&text);
                self.status = t.a("Opened <<1>>", &[&self.root.join("pod.ini").to_string_lossy()]);
            }
            Ok(None) => self.status = t.s("No pod.ini found; a new one will be created on save."),
            Err(e) => {
                self.dialog = Some(Dialog::Info { text: format!("{}\n{e}", t.s("pod.ini could not be read. Starting with an empty list:")), close: false });
            }
        }
        if let Some(from) = imported {
            self.status = t.a("Preferences imported from <<1>>", &[&from]);
        }
        self.mounted = self.saved.clone();
        self.rescan(host);
    }

    /// One of its windows over it (a dev check, `--panel kpodman-lite:<view>`): lists, prefs or about.
    pub fn open_view(&mut self, view: &str, host: &mut dyn PanelHost) {
        match view {
            "lists" => self.open_lists(host),
            "prefs" => self.open_prefs(),
            "about" => self.dialog = Some(Dialog::About),
            _ => {}
        }
    }

    fn system(&self) -> SystemPods {
        system_pods(self.game.unwrap_or(GameKind::Mtm), &self.prefs)
    }

    fn contents_of(&mut self, host: &mut dyn PanelHost, entry: &str) -> Option<PodContents> {
        let key = path_key(entry);
        if let Some(c) = self.contents.get(&key) {
            return c.clone();
        }
        let c = host.kpodman().and_then(|kl| kl.kl_contents(&self.root, entry));
        self.contents.insert(key, c.clone());
        c
    }

    /// The files the game needs that an entry's archive holds, as read (`PodContents::required_files`).
    fn required_files_of(&self) -> impl Fn(&str) -> Vec<String> + '_ {
        |p: &str| {
            self.contents
                .get(&path_key(p))
                .and_then(|c| c.as_ref())
                .map(|c| c.required_files.clone())
                .unwrap_or_default()
        }
    }

    /// The mounted rows marked as needed, by what the archives hold.
    fn mark_needed(&mut self) {
        let archives: Vec<Vec<String>> = self
            .mounted
            .iter()
            .map(|e| (self.required_files_of())(e))
            .collect();
        let needed = omc_rules::mounts::needed_archives(&archives);
        for row in &mut self.mounted_rows {
            row.needed = self
                .mounted
                .iter()
                .position(|e| path_key(e) == path_key(&row.path))
                .is_some_and(|i| needed[i]);
        }
    }

    /// Whether a mounted entry cannot be taken out (`mark_needed`).
    fn is_needed(&self, path: &str) -> bool {
        self.mounted_rows
            .iter()
            .any(|r| r.needed && path_key(&r.path) == path_key(path))
    }

    /// Rows for `entries`, the conflicts among them when `with_conflicts` (only where archives collide: a mount list).
    fn rows_for(&mut self, host: &mut dyn PanelHost, entries: &[String], with_conflicts: bool) -> (Vec<Row>, Conflicts) {
        let found: Vec<(String, Option<PodContents>)> = entries.iter().map(|e| (e.clone(), self.contents_of(host, e))).collect();
        let conflicts = if with_conflicts {
            detect_conflicts(&found.iter().map(|(p, c)| (p.clone(), c.as_ref())).collect::<Vec<_>>())
        } else {
            Conflicts::default()
        };
        let system = self.system();
        let rows = found
            .iter()
            .map(|(p, c)| Row {
                path: p.clone(),
                label: label(p, c.as_ref(), system.is_system(p), conflicts.for_pod(p)),
                needed: false,
            })
            .collect();
        (rows, conflicts)
    }

    /// The labels again, the disk not read (`RefreshAvailableFromKnown`).
    fn relabel(&mut self, host: &mut dyn PanelHost) {
        let known: Vec<String> = dedupe(&self.saved.iter().chain(&self.mounted).chain(&self.available).cloned().collect::<Vec<_>>());
        self.available = known.into_iter().filter(|k| !contains(&self.mounted, k) && self.contents_of(host, k).is_some()).collect();
        let mounted = self.mounted.clone();
        let (rows, conflicts) = self.rows_for(host, &mounted, true);
        self.mounted_rows = rows;
        self.conflicts = conflicts;
        self.mark_needed();
        let available = self.available.clone();
        self.available_rows = self.rows_for(host, &available, false).0;
        self.lists_relabel(host);
    }

    /// Refresh: the folders scanned again, every archive read again (`RefreshAvailablePods`).
    fn rescan(&mut self, host: &mut dyn PanelHost) {
        self.contents.clear();
        self.available = match host.kpodman() {
            Some(kl) => kl.kl_discover(&self.root, &self.prefs, &self.mounted),
            None => Vec::new(),
        };
        let available = self.available.clone();
        let mounted = self.mounted.clone();
        let (rows, conflicts) = self.rows_for(host, &mounted, true);
        self.mounted_rows = rows;
        self.conflicts = conflicts;
        self.mark_needed();
        self.available_rows = self.rows_for(host, &available, false).0;
        self.lists_relabel(host);
    }

    fn set_mounted(&mut self, entries: Vec<String>, host: &mut dyn PanelHost) {
        self.mounted = entries;
        self.relabel(host);
    }

    fn add_selected(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let picked = self.available_sel.paths(&self.available_rows);
        if picked.is_empty() {
            return;
        }
        let entries = add_entries(&self.mounted, &picked);
        self.available_sel = Sel::default();
        self.status = t.a("<<1>> added", &[&picked.len().to_string()]);
        self.set_mounted(entries, host);
    }

    fn remove_selected(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let picked = self.mounted_sel.paths(&self.mounted_rows);
        if picked.is_empty() {
            return;
        }
        let (entries, kept) = remove_entries(&self.mounted, &picked, &self.required_files_of());
        self.status = match kept.first() {
            Some(k) => why_required(t, k, true).unwrap_or_default(),
            None => String::new(),
        };
        self.mounted_sel.keys.retain(|k| kept.iter().any(|p| path_key(p) == *k));
        self.set_mounted(entries, host);
    }

    fn move_selected(&mut self, by: i32, host: &mut dyn PanelHost) {
        let picked = self.mounted_sel.paths(&self.mounted_rows);
        let [one] = picked.as_slice() else { return };
        let mut entries = self.mounted.clone();
        if move_entry(&mut entries, one, by) {
            self.set_mounted(entries, host);
        }
    }

    fn restore_stock(&mut self, minimal: bool, host: &mut dyn PanelHost) {
        let system = self.system();
        let root = self.root.clone();
        let entries = match host.kpodman() {
            Some(kl) => stock_entries(&system, minimal, &|p| kl_exists(kl, &root, p)),
            None => return,
        };
        self.set_mounted(entries, host);
    }

    fn sort_mounted(&mut self, host: &mut dyn PanelHost) {
        let mut entries = self.mounted.clone();
        sort_entries(&mut entries);
        self.set_mounted(entries, host);
    }

    /// Leave (Close, Escape): asked first when there are changes.
    pub fn request_close(&mut self) {
        if self.has_changes() {
            self.dialog = Some(Dialog::SavePrompt);
        } else {
            self.close();
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.dialog = None;
        self.lists.open = false;
        self.prefs_draft = None;
        // Back to the POD manager it was opened from, on the mounts as they now are.
        self.out.push(PanelAction::PodManager);
    }

    /// Save: `pod.ini.bak`, then `pod.ini`, then the archives mounted again as Reload POD.INI mounts them.
    fn save(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let lacking = missing_required(&self.mounted, &self.required_files_of());
        if !lacking.is_empty() {
            self.dialog = Some(Dialog::Info { text: t.a("The mounted PODs lack files the game needs to run (<<1>>). Add PODs holding them before saving.", &[&lacking.join(", ")]), close: false });
            return;
        }
        let text = pod_ini_text(&self.mounted);
        let root = self.root.clone();
        let saved = match host.kpodman() {
            Some(kl) => kl.kl_save_pod_ini(&root, &text),
            None => Err(t.s("Kpodman lite is not available here.")),
        };
        let backup = match saved {
            Ok(b) => b,
            Err(e) => {
                self.dialog = Some(Dialog::Info { text: format!("{}\n{e}", t.s("pod.ini could not be saved, so nothing was written.")), close: false });
                return;
            }
        };
        self.saved = self.mounted.clone();
        let found = host.inspect_install(&root);
        let mut mounts = self.mounts.clone();
        mounts.set_folder(Some(root.to_string_lossy().into_owned()));
        let restored = mounts.reload_pod_ini(&found.keys);
        let back: Vec<String> = restored.into_iter().filter(|r| found.keys.contains(r)).collect();
        let mut lines = vec![match backup {
            Some(_) => t.s("pod.ini saved. The old one is kept as pod.ini.bak."),
            None => t.s("pod.ini saved."),
        }];
        lines.push(t.a("<<1>> archives mounted, in POD.INI order.", &[&found.keys.len().to_string()]));
        if !back.is_empty() {
            lines.push(t.a("Mounted again (the POD manager had unmounted them): <<1>>.", &[&back.join(", ")]));
        }
        if !found.missing.is_empty() {
            lines.push(t.a("Listed but not in the folder: <<1>>.", &[&found.missing.join(", ")]));
        }
        self.mounts = mounts.clone();
        self.out.push(PanelAction::SetMounts(mounts));
        self.out.push(PanelAction::Remount);
        self.dialog = Some(Dialog::Info { text: lines.join("\n"), close: true });
    }

    fn export(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let Some(path) = host.pick_save(&t.s("Export POD List"), "pods.txt", &[("Text files", &["txt"])]) else { return };
        let text = export_text(&self.mounted);
        let r = match host.kpodman() {
            Some(kl) => kl.kl_write_text(&path, &text),
            None => return,
        };
        match r {
            Ok(()) => self.status = t.s("Exported POD list"),
            Err(e) => self.dialog = Some(Dialog::Info { text: e, close: false }),
        }
    }

    fn store_prefs(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        if let Some(kl) = host.kpodman() {
            if let Err(e) = kl.kl_save_preferences(&self.prefs) {
                self.dialog = Some(Dialog::Info { text: format!("{}\n{e}", t.s("Preferences could not be saved:")), close: false });
            }
        }
    }

    pub fn show(&mut self, ctx: &Context, strings: &Strings, host: &mut dyn PanelHost) -> Vec<PanelAction> {
        if !self.open {
            return std::mem::take(&mut self.out);
        }
        let t = Tr(strings);
        let topmost = self.dialog.is_none() && !self.lists.open && self.prefs_draft.is_none();
        if topmost && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.request_close();
        }
        let screen = ctx.content_rect();
        let size = egui::vec2((screen.width() - 32.0).clamp(480.0, 1180.0), (screen.height() - 32.0).clamp(320.0, 720.0));
        // The title bar's X closes as Close does: asked first when there are changes.
        let mut stays = true;
        egui::Window::new(APP_NAME)
            .id(Id::unique("omc-kpodman-lite"))
            .open(&mut stays)
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| self.main_ui(ui, &t, host));
        if !stays && topmost {
            self.request_close();
        }
        if self.lists.open {
            self.lists_ui(ctx, &t, host);
        }
        if self.prefs_draft.is_some() {
            self.prefs_ui(ctx, &t, host);
        }
        self.dialog_ui(ctx, &t, host);
        std::mem::take(&mut self.out)
    }

    fn main_ui(&mut self, ui: &mut Ui, t: &Tr, host: &mut dyn PanelHost) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(t.s("File"), |ui| {
                if ui.button(t.s("Export POD List...")).clicked() {
                    self.export(t, host);
                }
                ui.separator();
                if ui.button(t.s("Close")).clicked() {
                    self.request_close();
                }
            });
            ui.menu_button(t.s("Tools"), |ui| {
                if ui.button(t.s("Refresh")).clicked() {
                    self.rescan(host);
                    self.status = t.s("Refreshed available PODs");
                }
                if ui.button(t.s("Restore Stock PODs")).clicked() {
                    self.restore_stock(false, host);
                }
                if ui.button(t.s("Restore Minimal Stock PODs")).clicked() {
                    self.restore_stock(true, host);
                }
                if ui.button(t.s("Sort Mounted PODs")).clicked() {
                    self.sort_mounted(host);
                }
                ui.separator();
                if ui.button(t.s("POD List Manager")).clicked() {
                    self.open_lists(host);
                }
                if ui.button(t.s("Preferences")).clicked() {
                    self.open_prefs();
                }
            });
            ui.menu_button(t.s("Help"), |ui| {
                if ui.button(t.a("About <<1>>", &[APP_NAME])).clicked() {
                    self.dialog = Some(Dialog::About);
                }
            });
        });
        ui.separator();
        let body_h = (ui.available_height() - 70.0).max(120.0);
        let button_w = 120.0;
        let col_w = ((ui.available_width() - button_w - 2.0 * GAP) / 2.0).max(160.0);
        let mut act: Option<&'static str> = None;
        columns(ui, &[col_w, button_w, col_w], body_h, |i, ui| match i {
            0 => {
                let shown = self.mounted_rows.len();
                ui.strong(t.a("Mounted PODs (<<1>>)", &[&shown.to_string()]));
                filter_box(ui, t, &mut self.mounted_filter);
                if pod_list(ui, "omc-kpl-mounted", &self.mounted_rows, &self.mounted_filter, &mut self.mounted_sel, t, body_h - 52.0) {
                    act = Some("remove");
                }
            }
            1 => {
                ui.add_space(body_h * 0.25);
                let picked = self.mounted_sel.paths(&self.mounted_rows);
                let removable = picked.iter().any(|p| !self.is_needed(p));
                let wide = egui::vec2(button_w - 8.0, 24.0);
                if ui.add_enabled(!self.available_sel.keys.is_empty(), egui::Button::new(t.s("<< Add")).min_size(wide)).clicked() {
                    act = Some("add");
                }
                let remove = ui.add_enabled(
                    removable,
                    egui::Button::new(t.s("Remove >>")).min_size(wide),
                );
                let remove = match picked
                    .iter()
                    .find_map(|p| why_required(t, p, self.is_needed(p)))
                {
                    Some(why) if !removable => remove.on_disabled_hover_text(why),
                    _ => remove,
                };
                if remove.clicked() {
                    act = Some("remove");
                }
                let one = picked.len() == 1;
                if ui.add_enabled(one, egui::Button::new(t.s("Up")).min_size(wide)).clicked() {
                    act = Some("up");
                }
                if ui.add_enabled(one, egui::Button::new(t.s("Down")).min_size(wide)).clicked() {
                    act = Some("down");
                }
                if ui.add(egui::Button::new(t.s("Refresh")).min_size(wide)).clicked() {
                    act = Some("refresh");
                }
                if ui.add(egui::Button::new(t.s("POD Lists")).min_size(wide)).clicked() {
                    act = Some("lists");
                }
            }
            _ => {
                ui.strong(t.a("Available PODs (<<1>>)", &[&self.available_rows.len().to_string()]));
                filter_box(ui, t, &mut self.available_filter);
                if pod_list(ui, "omc-kpl-available", &self.available_rows, &self.available_filter, &mut self.available_sel, t, body_h - 52.0) {
                    act = Some("add");
                }
            }
        });
        match act {
            Some("add") => self.add_selected(t, host),
            Some("remove") => {
                let picked = self.mounted_sel.paths(&self.mounted_rows);
                if let Some(why) = picked
                    .iter()
                    .find_map(|p| why_required(t, p, self.is_needed(p)))
                    .filter(|_| picked.iter().all(|p| self.is_needed(p)))
                {
                    self.status = why;
                } else {
                    self.remove_selected(t, host);
                }
            }
            Some("up") => self.move_selected(-1, host),
            Some("down") => self.move_selected(1, host),
            Some("refresh") => {
                self.rescan(host);
                self.status = t.s("Refreshed available PODs");
            }
            Some("lists") => self.open_lists(host),
            _ => {}
        }
        ui.separator();
        ui.horizontal(|ui| {
            let missing = self.mounted_rows.iter().filter(|r| r.label.is_missing()).count();
            let counts = t.a("<<1>> entries, <<2>> missing, <<3>> conflicts.", &[&self.mounted.len().to_string(), &missing.to_string(), &self.conflicts.count().to_string()]);
            ui.label(counts);
            if self.has_changes() {
                ui.colored_label(Color32::from_rgb(220, 150, 45), t.s("Not saved"));
            }
            ui.weak(&self.status);
        });
        // Save and close (the user, 2026-12-03): pod.ini saved as Save in the leave prompt saves it, then the window
        // closes once its result is read; with nothing changed it just closes. Close asks first when there are changes.
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let wide = egui::vec2(110.0, 24.0);
                if ui.add(egui::Button::new(t.s("Close")).min_size(wide)).clicked() {
                    self.request_close();
                }
                if ui.add(egui::Button::new(t.s("Save and close")).min_size(wide)).clicked() {
                    if self.has_changes() {
                        self.save(t, host);
                    } else {
                        self.close();
                    }
                }
            });
        });
    }

    fn open_prefs(&mut self) {
        let p = self.prefs.clone();
        self.prefs_draft = Some(PrefsDraft { minimal: p.minimal_system_pod_files.join("\n"), additional: p.system_pod_files.join("\n"), prefs: p, folder_sel: None });
    }

    fn prefs_ui(&mut self, ctx: &Context, t: &Tr, host: &mut dyn PanelHost) {
        let Some(mut d) = self.prefs_draft.take() else { return };
        let mut answer: Option<bool> = None;
        let r = egui::Modal::new(Id::unique("omc-kpl-prefs")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(t.s("Preferences"));
            ui.horizontal(|ui| {
                ui.label(t.s("Folder depth (-1 = all):"));
                ui.add(egui::DragValue::new(&mut d.prefs.folder_depth).range(UNLIMITED_FOLDER_DEPTH..=99));
            });
            ui.checkbox(&mut d.prefs.sort_mounted_pods, t.s("Sort mounted PODs"));
            ui.label(t.s("Extra POD folders:"));
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("omc-kpl-folders").max_height(90.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, f) in d.prefs.extra_pod_folders.iter().enumerate() {
                        if ui.selectable_label(d.folder_sel == Some(i), f).clicked() {
                            d.folder_sel = Some(i);
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                if ui.button(t.s("Add Folder...")).clicked() {
                    if let Some(f) = host.pick_folder(&t.s("Choose POD Folder")) {
                        let abs = host.kpodman().map(|kl| kl.kl_absolute(&f)).unwrap_or_else(|| f.to_string_lossy().into_owned());
                        let mut folders = d.prefs.extra_pod_folders.clone();
                        folders.push(abs);
                        d.prefs.extra_pod_folders = sanitize_folders(&folders);
                    }
                }
                if ui.add_enabled(d.folder_sel.is_some(), egui::Button::new(t.s("Remove"))).clicked() {
                    if let Some(i) = d.folder_sel.take().filter(|&i| i < d.prefs.extra_pod_folders.len()) {
                        d.prefs.extra_pod_folders.remove(i);
                    }
                }
            });
            ui.weak(t.s("PODs found in the extra folders are written to pod.ini by their full path."));
            ui.label(t.s("MTM/default minimal system POD files:"));
            ui.add(egui::TextEdit::multiline(&mut d.minimal).desired_rows(5).desired_width(f32::INFINITY));
            ui.label(t.s("MTM/default additional system POD files:"));
            ui.add(egui::TextEdit::multiline(&mut d.additional).desired_rows(7).desired_width(f32::INFINITY));
            if matches!(self.game, Some(GameKind::Evo1 | GameKind::Evo2)) {
                ui.weak(t.s("This folder is a 4x4 Evolution game's: its own system PODs are used."));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(t.s("Save")).clicked() {
                    answer = Some(true);
                }
                if ui.button(t.s("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if r.should_close() && answer.is_none() {
            answer = Some(false);
        }
        match answer {
            None => self.prefs_draft = Some(d),
            Some(false) => {}
            Some(true) => {
                let lines = |s: &str| sanitize_pod_files(&s.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>());
                let previous = self.prefs.clone();
                let mut p = d.prefs;
                p.minimal_system_pod_files = lines(&d.minimal);
                p.system_pod_files = lines(&d.additional);
                // The saved lists and the always-include choice are the POD List Manager's: kept as they are.
                p.saved_pod_lists = previous.saved_pod_lists.clone();
                p.include_minimal_system_pods_on_use = previous.include_minimal_system_pods_on_use;
                self.prefs = p;
                self.store_prefs(t, host);
                if self.prefs.sort_mounted_pods {
                    let mut entries = self.mounted.clone();
                    sort_entries(&mut entries);
                    self.mounted = entries;
                }
                if previous.extra_pod_folders != self.prefs.extra_pod_folders || previous.folder_depth != self.prefs.folder_depth {
                    self.rescan(host);
                } else {
                    self.relabel(host);
                }
            }
        }
    }

    // ---------------------------------------------------------------- POD List Manager

    fn open_lists(&mut self, host: &mut dyn PanelHost) {
        self.lists = Lists { open: true, selected: self.prefs.saved_pod_lists.first().map(|l| l.id.clone()), ..Lists::default() };
        self.lists.editor = self.prefs.saved_pod_lists.first().map(|l| dedupe(&l.entries)).unwrap_or_default();
        self.lists_relabel(host);
    }

    fn select_list(&mut self, id: Option<String>, host: &mut dyn PanelHost) {
        self.lists.editor = id.as_ref().and_then(|id| self.prefs.saved_pod_lists.iter().find(|l| &l.id == id)).map(|l| dedupe(&l.entries)).unwrap_or_default();
        self.lists.selected = id;
        self.lists.editor_sel = Sel::default();
        self.lists.available_sel = Sel::default();
        self.lists_relabel(host);
    }

    fn known(&self) -> Vec<String> {
        self.mounted.iter().chain(&self.available).cloned().collect()
    }

    /// The editor's rows and its status (`ReplaceEditorEntries`, `UpdateValidationLabel`).
    fn lists_relabel(&mut self, host: &mut dyn PanelHost) {
        if !self.lists.open {
            return;
        }
        let editor = self.lists.editor.clone();
        let (rows, conflicts) = self.rows_for(host, &editor, true);
        let available: Vec<String> = self.available.iter().filter(|a| !contains(&editor, a)).cloned().collect();
        self.lists.available_rows = self.rows_for(host, &available, false).0;
        let missing = rows.iter().filter(|r| r.label.is_missing()).count();
        self.lists.editor_rows = rows;
        self.lists.status = format!("{}|{}|{}", editor.len(), missing, conflicts.count());
    }

    fn set_editor(&mut self, entries: Vec<String>, host: &mut dyn PanelHost) {
        self.lists.editor = dedupe(&entries);
        self.lists_relabel(host);
    }

    fn replace_list(&mut self, list: SavedPodList, t: &Tr, host: &mut dyn PanelHost) {
        let mut lists = self.prefs.saved_pod_lists.clone();
        match lists.iter_mut().find(|l| l.id == list.id) {
            Some(l) => *l = list,
            None => lists.push(list),
        }
        self.prefs.saved_pod_lists = lists;
        self.store_prefs(t, host);
    }

    fn now(&self, host: &mut dyn PanelHost) -> String {
        host.kpodman().map(|kl| kl.kl_now()).unwrap_or_default()
    }

    fn selected_list(&self) -> Option<&SavedPodList> {
        let id = self.lists.selected.as_ref()?;
        self.prefs.saved_pod_lists.iter().find(|l| &l.id == id)
    }

    /// Use This List (`UseSelectedList`): the list, the minimal system PODs first when asked, into Mounted PODs after
    /// the missing files and the conflicts are said. `pod.ini` is written when the window is left and saved.
    fn use_list(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let Some(list) = self.selected_list().cloned() else { return };
        let root = self.root.clone();
        let known = self.known();
        let editor = self.lists.editor.clone();
        let system = self.system();
        let include = self.prefs.include_minimal_system_pods_on_use;
        let Some(kl) = host.kpodman() else { return };
        let exists = |p: &str| kl_exists(kl, &root, p);
        let (existing, missing) = validate(&editor, &known, &exists);
        let minimal = stock_entries(&system, true, &exists);
        let entries = entries_for_use(&existing, &minimal, include);
        let mut lines = Vec::new();
        if !missing.is_empty() {
            lines.push(format!("{}\n{}", t.s("The following POD files will be removed because they are missing:"), missing.join("\n")));
        }
        let found: Vec<(String, Option<PodContents>)> = entries.iter().map(|e| (e.clone(), self.contents_of(host, e))).collect();
        let conflicts = detect_conflicts(&found.iter().map(|(p, c)| (p.clone(), c.as_ref())).collect::<Vec<_>>());
        if conflicts.count() > 0 {
            lines.push(format!("{}\n{}", t.s("The following SIT/SI2/SI3/TRK files have name conflicts:"), conflicts.warning_text()));
        }
        lines.push(t.s("The list is now in Mounted PODs. pod.ini is written when you leave Kpodman lite and save."));
        let now = self.now(host);
        self.replace_list(list.with_entries(&existing, &now), t, host);
        self.set_mounted(entries, host);
        self.status = t.s("Updated mounted POD list");
        self.dialog = Some(Dialog::Info { text: lines.join("\n\n"), close: false });
    }

    fn import_list(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let picked = host.pick_open(&t.s("Import pod.ini"), &[("POD INI files", &["ini", "INI"])], false);
        let Some(path) = picked.into_iter().next() else { return };
        let now = self.now(host);
        let Some(kl) = host.kpodman() else { return };
        match kl.kl_read_text(&path) {
            Ok(text) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let list = import_pod_ini(&text, &name, &now, &self.prefs.saved_pod_lists);
                self.dialog = Some(Dialog::Prompt { title: t.s("List name:"), text: list.name.clone(), purpose: Purpose::Import(Box::new(list)) });
            }
            Err(e) => self.dialog = Some(Dialog::Info { text: format!("{}\n{e}", t.s("pod.ini could not be imported:")), close: false }),
        }
    }

    fn lists_ui(&mut self, ctx: &Context, t: &Tr, host: &mut dyn PanelHost) {
        let screen = ctx.content_rect();
        let size = egui::vec2((screen.width() - 64.0).clamp(480.0, 1120.0), (screen.height() - 64.0).clamp(300.0, 660.0));
        let mut act: Option<&'static str> = None;
        let mut pick: Option<Option<String>> = None;
        let mut open = true;
        egui::Window::new(t.s("POD List Manager"))
            .id(Id::unique("omc-kpl-lists"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .open(&mut open)
            .show(ctx, |ui| {
                let body_h = (ui.available_height() - 72.0).max(120.0);
                let lists_w = 200.0;
                let button_w = 110.0;
                let col_w = ((ui.available_width() - lists_w - button_w - 3.0 * GAP) / 2.0).max(140.0);
                columns(ui, &[lists_w, col_w, button_w, col_w], body_h, |i, ui| match i {
                    0 => {

                        ui.strong(t.s("Saved Lists"));
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            egui::ScrollArea::vertical().id_salt("omc-kpl-saved").max_height(body_h - 70.0).auto_shrink([false, false]).show(ui, |ui| {
                                for l in &self.prefs.saved_pod_lists {
                                    if ui.selectable_label(self.lists.selected.as_ref() == Some(&l.id), &l.name).clicked() {
                                        pick = Some(Some(l.id.clone()));
                                    }
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            if ui.button(t.s("New")).clicked() {
                                act = Some("new");
                            }
                            if ui.add_enabled(self.lists.selected.is_some(), egui::Button::new(t.s("Rename"))).clicked() {
                                act = Some("rename");
                            }
                            if ui.add_enabled(self.lists.selected.is_some(), egui::Button::new(t.s("Delete"))).clicked() {
                                act = Some("delete");
                            }
                        });
                    }
                    1 => {
                        ui.strong(t.a("List PODs (<<1>>)", &[&self.lists.editor_rows.len().to_string()]));
                        filter_box(ui, t, &mut self.lists.editor_filter);
                        if pod_list(ui, "omc-kpl-editor", &self.lists.editor_rows, &self.lists.editor_filter, &mut self.lists.editor_sel, t, body_h - 52.0) {
                            act = Some("remove");
                        }
                    }
                    2 => {

                        ui.add_space(body_h * 0.25);
                        let wide = egui::vec2(button_w - 8.0, 24.0);
                        for (label, what) in [("<< Add", "add"), ("Remove >>", "remove"), ("Up", "up"), ("Down", "down"), ("Refresh", "refresh")] {
                            if ui.add(egui::Button::new(t.s(label)).min_size(wide)).clicked() {
                                act = Some(what);
                            }
                        }
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            ui.strong(t.a("Available PODs (<<1>>)", &[&self.lists.available_rows.len().to_string()]));
                            if ui.button(t.s("Add...")).on_hover_text(t.s("Add POD files from anywhere on disk to this list")).clicked() {
                                act = Some("files");
                            }
                        });
                        filter_box(ui, t, &mut self.lists.available_filter);
                        if pod_list(ui, "omc-kpl-list-available", &self.lists.available_rows, &self.lists.available_filter, &mut self.lists.available_sel, t, body_h - 52.0) {
                            act = Some("add");
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(t.s("Add current POD files")).clicked() {
                        act = Some("current");
                    }
                    let mut include = self.prefs.include_minimal_system_pods_on_use;
                    if ui.checkbox(&mut include, t.s("Always include minimal system PODs")).changed() {
                        self.prefs.include_minimal_system_pods_on_use = include;
                        act = Some("store");
                    }
                    let parts: Vec<&str> = self.lists.status.split('|').collect();
                    if let [n, m, k] = parts.as_slice() {
                        ui.label(t.a("<<1>> entries, <<2>> missing, <<3>> conflicts.", &[n, m, k]));
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(t.s("Import pod.ini...")).clicked() {
                        act = Some("import");
                    }
                    let some = self.lists.selected.is_some();
                    if ui.add_enabled(some, egui::Button::new(t.s("Save List"))).clicked() {
                        act = Some("save");
                    }
                    if ui.add_enabled(some, egui::Button::new(t.s("Use This List"))).clicked() {
                        act = Some("use");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t.s("Close")).clicked() {
                            act = Some("close");
                        }
                    });
                });
            });
        if !open {
            act = Some("close");
        }
        if let Some(id) = pick {
            self.select_list(id, host);
        }
        let now = self.now(host);
        match act {
            Some("new") => self.dialog = Some(Dialog::Prompt { title: t.s("New list name:"), text: t.s("New POD List"), purpose: Purpose::New }),
            Some("rename") => {
                if let Some(l) = self.selected_list() {
                    self.dialog = Some(Dialog::Prompt { title: t.s("Rename list:"), text: l.name.clone(), purpose: Purpose::Rename(l.id.clone()) });
                }
            }
            Some("delete") => {
                if let Some(l) = self.selected_list() {
                    self.dialog = Some(Dialog::ConfirmDelete(l.id.clone()));
                }
            }
            Some("add") => {
                let picked = self.lists.available_sel.paths(&self.lists.available_rows);
                let mut e = self.lists.editor.clone();
                e.extend(picked);
                self.lists.available_sel = Sel::default();
                self.set_editor(e, host);
            }
            Some("remove") => {
                let picked = self.lists.editor_sel.paths(&self.lists.editor_rows);
                let e: Vec<String> = self.lists.editor.iter().filter(|x| !contains(&picked, x)).cloned().collect();
                self.lists.editor_sel = Sel::default();
                self.set_editor(e, host);
            }
            Some(dir @ ("up" | "down")) => {
                let picked = self.lists.editor_sel.paths(&self.lists.editor_rows);
                if let [one] = picked.as_slice() {
                    let mut e = self.lists.editor.clone();
                    if move_entry(&mut e, one, if dir == "up" { -1 } else { 1 }) {
                        self.set_editor(e, host);
                    }
                }
            }
            Some("refresh") => self.rescan(host),
            Some("files") => {
                let files = host.pick_open(&t.s("Add POD Files"), &[("POD files", &["pod", "POD"])], true);
                let root = self.root.to_string_lossy().into_owned();
                let mut e = self.lists.editor.clone();
                e.extend(files.iter().map(|f| mount_entry_for(&root, &f.to_string_lossy())));
                self.set_editor(e, host);
            }
            Some("current") => {
                let mut e = self.mounted.clone();
                e.extend(self.lists.editor.iter().cloned());
                self.set_editor(e, host);
            }
            Some("store") => self.store_prefs(t, host),
            Some("import") => self.import_list(t, host),
            Some("save") => {
                if let Some(l) = self.selected_list().cloned() {
                    let e = self.lists.editor.clone();
                    self.replace_list(l.with_entries(&e, &now), t, host);
                }
            }
            Some("use") => self.use_list(t, host),
            Some("close") => self.lists.open = false,
            _ => {}
        }
    }

    fn dialog_ui(&mut self, ctx: &Context, t: &Tr, host: &mut dyn PanelHost) {
        let Some(dialog) = self.dialog.take() else { return };
        match dialog {
            Dialog::SavePrompt => {
                let mut answer = None;
                let r = egui::Modal::new(Id::unique("omc-kpl-save")).show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(t.s("Save changes to pod.ini?"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(t.s("Save")).clicked() {
                            answer = Some(0);
                        }
                        if ui.button(t.s("Don't save")).clicked() {
                            answer = Some(1);
                        }
                        if ui.button(t.s("Cancel")).clicked() {
                            answer = Some(2);
                        }
                    });
                });
                if r.should_close() && answer.is_none() {
                    answer = Some(2);
                }
                match answer {
                    None => self.dialog = Some(Dialog::SavePrompt),
                    Some(0) => self.save(t, host),
                    Some(1) => self.close(),
                    _ => {}
                }
            }
            Dialog::Info { text, close } => {
                let r = egui::Modal::new(Id::unique("omc-kpl-info")).show(ctx, |ui| {
                    ui.set_max_width(480.0);
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| ui.label(&text));
                    ui.add_space(8.0);
                    ui.button(t.s("OK")).clicked()
                });
                if r.inner || r.should_close() {
                    if close {
                        self.close();
                    }
                } else {
                    self.dialog = Some(Dialog::Info { text, close });
                }
            }
            Dialog::Prompt { title, mut text, purpose } => {
                let mut answer = None;
                let r = egui::Modal::new(Id::unique("omc-kpl-prompt")).show(ctx, |ui| {
                    ui.set_max_width(360.0);
                    ui.label(&title);
                    let edit = ui.text_edit_singleline(&mut text);
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        answer = Some(true);
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(t.s("OK")).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(t.s("Cancel")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
                if r.should_close() && answer.is_none() {
                    answer = Some(false);
                }
                match answer {
                    None => self.dialog = Some(Dialog::Prompt { title, text, purpose }),
                    Some(false) => {}
                    Some(true) => self.prompted(&text, purpose, t, host),
                }
            }
            Dialog::ConfirmDelete(id) => {
                let name = self.prefs.saved_pod_lists.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
                let mut answer = None;
                let r = egui::Modal::new(Id::unique("omc-kpl-delete")).show(ctx, |ui| {
                    ui.label(t.a("Delete \"<<1>>\"?", &[&name]));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button(t.s("Delete")).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(t.s("Cancel")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
                if r.should_close() && answer.is_none() {
                    answer = Some(false);
                }
                match answer {
                    None => self.dialog = Some(Dialog::ConfirmDelete(id)),
                    Some(false) => {}
                    Some(true) => {
                        self.prefs.saved_pod_lists.retain(|l| l.id != id);
                        self.store_prefs(t, host);
                        let first = self.prefs.saved_pod_lists.first().map(|l| l.id.clone());
                        self.select_list(first, host);
                    }
                }
            }
            Dialog::About => {
                let r = egui::Modal::new(Id::unique("omc-kpl-about")).show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.vertical_centered(|ui| {
                        // KPodman's About (AboutForm.cs): its name, what it is, its author and the site, OpenMTM2's
                        // page above KPodman's own.
                        ui.heading(APP_NAME);
                        ui.label(t.a("Based on Kpodman <<1>>", &[KPODMAN_VERSION]));
                        ui.label(t.s("POD mounting utility for TRI games"));
                        ui.label(KPODMAN_CREDIT);
                        ui.add_space(6.0);
                        for site in omc_rules::kpodman_lite::SITES {
                            ui.label(site);
                        }
                        ui.add_space(6.0);
                        ui.label(t.s("Apache License 2.0"));
                        ui.add_space(8.0);
                        ui.button(t.s("Close")).clicked()
                    })
                    .inner
                });
                if !(r.inner || r.should_close()) {
                    self.dialog = Some(Dialog::About);
                }
            }
        }
    }

    fn prompted(&mut self, text: &str, purpose: Purpose, t: &Tr, host: &mut dyn PanelHost) {
        let now = self.now(host);
        match purpose {
            Purpose::New => {
                if text.trim().is_empty() {
                    return;
                }
                let list = SavedPodList::create(text, &[], &now, &self.prefs.saved_pod_lists);
                let id = list.id.clone();
                self.replace_list(list, t, host);
                self.select_list(Some(id), host);
            }
            Purpose::Rename(id) => {
                if text.trim().is_empty() {
                    return;
                }
                if let Some(l) = self.prefs.saved_pod_lists.iter().find(|l| l.id == id).cloned() {
                    let e = self.lists.editor.clone();
                    self.replace_list(l.with_name(text, &now).with_entries(&e, &now), t, host);
                }
            }
            Purpose::Import(list) => {
                let list = if text.trim().is_empty() { *list } else { list.with_name(text, &now) };
                let id = list.id.clone();
                self.replace_list(list, t, host);
                self.select_list(Some(id), host);
            }
        }
    }
}

/// Why an archive cannot be taken out, in the table in force: OMC needs what it holds (`Row::needed`).
fn why_required(t: &Tr, path: &str, needed: bool) -> Option<String> {
    needed.then(|| {
        t.a(
            "<<1>> is needed to run OpenMTM2 and cannot be removed.",
            &[&omc_rules::mounts::pod_file_name(path)],
        )
    })
}

fn kl_exists(kl: &dyn KpodmanHost, root: &Path, entry: &str) -> bool {
    kl.kl_exists(root, entry)
}

/// The gap between columns, points.
const GAP: f32 = 8.0;

/// Columns of the given widths side by side, `height` tall, each laid out and clipped in its own rect; `f` fills
/// column `i`.
fn columns(ui: &mut Ui, widths: &[f32], height: f32, mut f: impl FnMut(usize, &mut Ui)) {
    let top = ui.cursor().min;
    let mut x = top.x;
    let mut all = egui::Rect::NOTHING;
    for (i, w) in widths.iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(x, top.y), egui::vec2(*w, height));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
        child.shrink_clip_rect(r);
        f(i, &mut child);
        all = all.union(r);
        x += w + GAP;
    }
    ui.advance_cursor_after_rect(all);
}

fn filter_box(ui: &mut Ui, t: &Tr, filter: &mut String) {
    ui.horizontal(|ui| {
        ui.label(t.s("Filter:"));
        ui.add(egui::TextEdit::singleline(filter).desired_width(f32::INFINITY));
    });
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// A row as `PodListBox` draws it: the path strong, then the groups in their colours.
fn row_job(ui: &Ui, row: &Row, t: &Tr, selected: bool) -> LayoutJob {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let visuals = &ui.visuals();
    let plain = if selected { visuals.selection.stroke.color } else { visuals.text_color() };
    let strong = if selected { plain } else { visuals.strong_text_color() };
    let gray = Color32::from_rgb(150, 150, 150);
    let mut job = LayoutJob::default();
    let fmt = |color: Color32| TextFormat { font_id: font.clone(), color, ..Default::default() };
    job.append(&row.path, 0.0, fmt(strong));
    if row.label.groups.is_empty() {
        return job;
    }
    job.append(" [", 0.0, fmt(plain));
    let word = |w: &str| t.s(w);
    for (i, g) in row.label.groups.iter().enumerate() {
        if i > 0 {
            job.append("; ", 0.0, fmt(if selected { plain } else { gray }));
        }
        job.append(&g.text(&word), 0.0, fmt(if selected { plain } else { rgb(g.tag.rgb()) }));
    }
    job.append("]", 0.0, fmt(plain));
    job
}

/// A multi-select list of rows under `filter`. Click picks one, Ctrl or Cmd adds, Shift picks a run. True on a
/// double click (the row it was on is then the one selected).
fn pod_list(ui: &mut Ui, id: &str, rows: &[Row], filter: &str, sel: &mut Sel, t: &Tr, height: f32) -> bool {
    let word = |w: &str| t.s(w);
    let shown: Vec<&Row> = rows.iter().filter(|r| matches_filter(&r.path, &r.label.text_with(&word), filter)).collect();
    let mut double = false;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        egui::ScrollArea::both().id_salt(id).max_height(height.max(60.0)).auto_shrink([false, false]).show(ui, |ui| {
            for (i, row) in shown.iter().enumerate() {
                let on = sel.has(&row.path);
                let r = ui
                    .add(egui::Button::selectable(on, egui::WidgetText::from(row_job(ui, row, t, on))).wrap_mode(egui::TextWrapMode::Extend))
                    .on_hover_text(match why_required(t, &row.path, row.needed) {
                        Some(why) => format!("{}\n{}", row.path, why),
                        None => row.path.clone(),
                    });
                if r.double_clicked() {
                    sel.keys = vec![path_key(&row.path)];
                    sel.anchor = Some(i);
                    double = true;
                } else if r.clicked() {
                    let m = ui.input(|i| i.modifiers);
                    let key = path_key(&row.path);
                    if m.shift {
                        let from = sel.anchor.unwrap_or(i).min(shown.len().saturating_sub(1));
                        let (a, b) = (from.min(i), from.max(i));
                        sel.keys = shown[a..=b].iter().map(|r| path_key(&r.path)).collect();
                    } else if m.command {
                        if on {
                            sel.keys.retain(|k| *k != key);
                        } else {
                            sel.keys.push(key);
                        }
                        sel.anchor = Some(i);
                    } else {
                        sel.keys = vec![key];
                        sel.anchor = Some(i);
                    }
                }
            }
        });
    });
    double
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{FileFilter, GameFolder, InstallCheck};
    use omc_rules::graphics::Hardware;
    use omc_rules::settings::Settings;
    use std::cell::RefCell;

    /// The disk in memory: the folder's files and their contents, what was written.
    #[derive(Default)]
    struct Host {
        pod_ini: Option<String>,
        files: Vec<(String, PodContents)>,
        written: RefCell<Vec<(String, String)>>,
        prefs: Preferences,
    }

    impl KpodmanHost for Host {
        fn kl_read_pod_ini(&mut self, _: &Path) -> Result<Option<String>, String> {
            Ok(self.pod_ini.clone())
        }
        fn kl_save_pod_ini(&mut self, _: &Path, text: &str) -> Result<Option<PathBuf>, String> {
            let had = self.pod_ini.replace(text.to_string());
            self.written.borrow_mut().push(("pod.ini".into(), text.into()));
            Ok(had.map(|_| PathBuf::from("pod.ini.bak")))
        }
        fn kl_discover(&mut self, _: &Path, _: &Preferences, mounted: &[String]) -> Vec<String> {
            self.files.iter().map(|(p, _)| p.clone()).filter(|p| !contains(mounted, p)).collect()
        }
        fn kl_contents(&mut self, _: &Path, entry: &str) -> Option<PodContents> {
            self.files.iter().find(|(p, _)| path_key(p) == path_key(entry)).map(|(_, c)| c.clone())
        }
        fn kl_exists(&self, _: &Path, entry: &str) -> bool {
            self.files.iter().any(|(p, _)| path_key(p) == path_key(entry))
        }
        fn kl_root_files(&mut self, _: &Path) -> Vec<String> {
            vec!["MONSTER.EXE".into()]
        }
        fn kl_load_preferences(&mut self) -> (Preferences, Option<String>) {
            (self.prefs.clone(), None)
        }
        fn kl_save_preferences(&mut self, prefs: &Preferences) -> Result<(), String> {
            self.prefs = prefs.clone();
            Ok(())
        }
        fn kl_read_text(&mut self, _: &Path) -> Result<String, String> {
            Ok("2\r\nb.pod\r\ngone.pod\r\n".into())
        }
        fn kl_write_text(&mut self, p: &Path, text: &str) -> Result<(), String> {
            self.written.borrow_mut().push((p.to_string_lossy().into_owned(), text.into()));
            Ok(())
        }
        fn kl_absolute(&mut self, folder: &Path) -> String {
            folder.to_string_lossy().into_owned()
        }
        fn kl_now(&self) -> String {
            "2026-12-03T00:00:00.000Z".into()
        }
    }

    impl PanelHost for Host {
        fn features(&self) -> omc_rules::mounts::GameFeatures {
            Default::default()
        }
        fn loc_files(&self) -> Vec<String> {
            Vec::new()
        }
        fn has_videos(&self) -> bool {
            false
        }
        fn hardware(&self) -> Hardware {
            Hardware::default()
        }
        fn pad_buttons(&mut self) -> Vec<bool> {
            Vec::new()
        }
        fn test_rumble(&mut self) -> &'static str {
            "no gamepad"
        }
        fn is_fullscreen(&self) -> bool {
            false
        }
        fn pick_open(&mut self, _: &str, _: &[FileFilter<'_>], _: bool) -> Vec<PathBuf> {
            vec![PathBuf::from("/game/other.ini")]
        }
        fn pick_save(&mut self, _: &str, _: &str, _: &[FileFilter<'_>]) -> Option<PathBuf> {
            Some(PathBuf::from("/out/pods.txt"))
        }
        fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
            None
        }
        fn export_settings(&mut self, _: &Settings, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn import_settings(&mut self, _: &Path, c: &Settings) -> Result<Settings, String> {
            Ok(c.clone())
        }
        fn inspect_install(&mut self, _: &Path) -> InstallCheck {
            let keys = self.pod_ini.as_deref().map(read_pod_ini).unwrap_or_default().iter().map(|k| k.to_uppercase()).collect();
            InstallCheck { ok: true, keys, ..Default::default() }
        }
        fn inspect_game_folder(&mut self, _: &Path) -> Result<GameFolder, String> {
            Err(String::new())
        }
        fn file_game(&mut self, _: &Path) -> Option<String> {
            None
        }
        fn pod_rows(&mut self, _: &Mounts) -> Vec<super::super::PodRow> {
            Vec::new()
        }
        fn kpodman(&mut self) -> Option<&mut dyn KpodmanHost> {
            Some(self)
        }
    }

    fn c(tracks: &[&str]) -> PodContents {
        PodContents { tracks: tracks.iter().map(|s| s.to_string()).collect(), track_titles: tracks.iter().map(|s| format!("{s}.SIT")).collect(), ..Default::default() }
    }

    fn every_required_file() -> PodContents {
        let required_files = omc_rules::mounts::REQUIRED_ROLES.iter().flat_map(|(_, f)| f.iter().map(|p| p.replace(".*", ".WAV").replace('*', "X"))).collect();
        PodContents { required_files, ..Default::default() }
    }

    fn host() -> Host {
        Host {
            pod_ini: Some("2\r\nui.pod\r\na.pod\r\n".into()),
            // ui.pod holds every file the game needs (`REQUIRED_ROLES`), whatever its name.
            files: vec![("ui.pod".into(), every_required_file()), ("a.pod".into(), c(&["DEMO"])), ("b.pod".into(), c(&["DEMO"]))],
            ..Default::default()
        }
    }

    fn opened(h: &mut Host) -> KpodmanLite {
        let mut k = KpodmanLite::new();
        let mounts = Mounts { folder: Some("/game".into()), unmounted: vec!["B.POD".into()], ..Default::default() };
        k.open(&mounts, &Strings::default(), h);
        k
    }

    #[test]
    fn opens_on_pod_ini_and_lists_the_rest() {
        let mut h = host();
        let k = opened(&mut h);
        assert_eq!(k.mounted, ["ui.pod", "a.pod"]);
        assert_eq!(k.available, ["b.pod"]);
        assert_eq!(k.mounted_rows[0].label.text(), "ui.pod [System]");
        assert_eq!(k.mounted_rows[1].label.text(), "a.pod [Track:DEMO]");
        assert!(!k.has_changes());
    }

    #[test]
    fn a_required_pod_stays_and_conflicts_show() {
        let mut h = host();
        let mut k = opened(&mut h);
        let t = Tr(&Strings::default());
        k.mounted_sel.keys = vec!["ui.pod".into()];
        k.remove_selected(&t, &mut h);
        assert_eq!(k.mounted, ["ui.pod", "a.pod"]);
        assert!(k.status.contains("UI.POD"));
        k.available_sel.keys = vec!["b.pod".into()];
        k.add_selected(&t, &mut h);
        assert_eq!(k.mounted, ["ui.pod", "a.pod", "b.pod"]);
        assert_eq!(k.conflicts.titles, ["DEMO.SIT"]);
        assert_eq!(k.mounted_rows[2].label.text(), "b.pod [Conflict: DEMO.SIT; Track:DEMO]");
        assert!(k.has_changes());
    }

    #[test]
    fn leaving_asks_and_save_writes_then_remounts() {
        let mut h = host();
        let mut k = opened(&mut h);
        let t = Tr(&Strings::default());
        k.available_sel.keys = vec!["b.pod".into()];
        k.add_selected(&t, &mut h);
        k.request_close();
        assert!(matches!(k.dialog, Some(Dialog::SavePrompt)));
        // The required archives must be there.
        k.mounted.retain(|e| e != "ui.pod");
        k.save(&t, &mut h);
        assert!(matches!(&k.dialog, Some(Dialog::Info { close: false, .. })));
        assert!(h.written.borrow().is_empty());
        let mut k = opened(&mut h);
        k.available_sel.keys = vec!["b.pod".into()];
        k.add_selected(&t, &mut h);
        // The files the game needs are there (all in ui.pod), whatever the archives' names.
        k.mounted = vec!["startup.pod".into(), "ui.pod".into(), "b.pod".into()];
        k.save(&t, &mut h);
        assert_eq!(h.written.borrow()[0].1, "3\r\nstartup.pod\r\nui.pod\r\nb.pod\r\n");
        let Some(Dialog::Info { text, close: true }) = &k.dialog else { panic!("{:?}", k.dialog) };
        assert!(text.contains("pod.ini.bak") && text.contains("Mounted again") && text.contains("B.POD"), "{text}");
        assert!(matches!(&k.out[0], PanelAction::SetMounts(m) if m.unmounted.is_empty() && m.order[0] == "install:STARTUP.POD"));
        assert_eq!(k.out[1], PanelAction::Remount);
    }

    #[test]
    fn dont_save_drops_the_changes() {
        let mut h = host();
        let mut k = opened(&mut h);
        let t = Tr(&Strings::default());
        k.available_sel.keys = vec!["b.pod".into()];
        k.add_selected(&t, &mut h);
        k.request_close();
        k.close();
        assert!(!k.is_open());
        assert!(h.written.borrow().is_empty());
        assert_eq!(k.out, [PanelAction::PodManager]);
    }

    #[test]
    fn a_saved_list_is_used_and_exported() {
        let mut h = host();
        let mut k = opened(&mut h);
        let t = Tr(&Strings::default());
        k.open_lists(&mut h);
        k.import_list(&t, &mut h);
        let Some(Dialog::Prompt { text, purpose, .. }) = k.dialog.take() else { panic!() };
        assert_eq!(text, "other");
        k.prompted("Mine", purpose, &t, &mut h);
        assert_eq!(h.prefs.saved_pod_lists[0].name, "Mine");
        assert_eq!(k.lists.editor, ["b.pod", "gone.pod"]);
        k.use_list(&t, &mut h);
        // The missing file is dropped, the minimal system PODs come first (resolved on disk where they are there).
        assert_eq!(k.mounted, ["fixmore4.pod", "startup.pod", "music.pod", "sound.pod", "truck2.pod", "cockpit.pod", "ui.pod", "b.pod"]);
        let Some(Dialog::Info { text, .. }) = &k.dialog else { panic!() };
        assert!(text.contains("gone.pod"));
        assert_eq!(h.prefs.saved_pod_lists[0].entries, ["b.pod"]);
        k.export(&t, &mut h);
        assert!(h.written.borrow()[0].1.starts_with("# Kpodman lite mounted POD list\r\n# Count: 8\r\nfixmore4.pod\r\n"));
        // Drawn once, every window up.
        let ctx = Context::default();
        k.dialog = Some(Dialog::About);
        k.open_prefs();
        crate::panels::test_pass(&ctx, |ctx| {
            k.show(ctx, &Strings::default(), &mut h);
        });
        assert!(k.is_open());
    }
}
