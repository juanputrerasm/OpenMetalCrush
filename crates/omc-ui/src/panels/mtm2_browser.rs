//! The POD manager's mtm2.com tab. Ports OpenMTM2 `src/ui/pod-browser.js` (Community Patch 4 beta 0.55's Pod Manager,
//! docs/CP4_EXE_ANALYSIS.md 22 there): mtm2.com's tracks and trucks, searched, filtered and sorted
//! (`omc_rules::pod_catalog`), with a Download button. The fetching, the unpacking and the writing are the app's
//! (`Mtm2Host`, `openmetalcrush::pod_downloads`): a download's PODs go to the game folder's `NewDownloads` and are added
//! at the end of its `pod.ini`, as CP4 does, so closing the manager mounts them.

use super::widgets::{muted, Tr};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use omc_rules::pod_catalog::{browse, catalog_types, install_verdict, Browse, Catalog, CatalogItem, Kind, Sort, SUPPORTED_MINBUILD};
use std::collections::HashMap;
use std::sync::Arc;

/// Rows shown before Show more (`PAGE`).
const PAGE: usize = 100;

/// What the downloads service reports.
#[derive(Debug, Clone)]
pub enum Mtm2Event {
    /// A kind's catalog: `stale` when the kept copy is shown because mtm2.com could not be asked (`note` says why).
    Catalog { kind: Kind, catalog: Arc<Catalog>, stale: bool, note: Option<String> },
    /// No catalog: mtm2.com could not be read and none is kept.
    CatalogFailed { kind: Kind, message: String },
    /// A download's progress, in bytes (`total` 0 when unknown).
    Progress { kind: Kind, id: i64, done: u64, total: u64 },
    /// Unpacking and checking.
    Checking { kind: Kind, id: i64 },
    /// Installed: the PODs written and added to `pod.ini`.
    Installed { kind: Kind, id: i64, sha256: String, pods: Vec<String> },
    InstallFailed { kind: Kind, id: i64, message: String },
    /// A thumbnail, decoded to RGBA.
    Thumb { url: String, size: [usize; 2], rgba: Vec<u8> },
    /// A thumbnail that could not be read (it stays a grey box).
    ThumbFailed { url: String },
}

/// The machine side of the tab: mtm2.com fetched on a thread of its own, the game folder written.
pub trait Mtm2Host {
    /// The catalog of `kind`: the kept one while it is fresh unless `force` (an `Mtm2Event::Catalog` follows).
    fn load_catalog(&mut self, kind: Kind, force: bool);
    /// Download `item`, check it, write its PODs into `root`'s download folder and add them to its `pod.ini`.
    fn install(&mut self, item: CatalogItem, root: String);
    /// Stop the download under way (an `Mtm2Event::InstallFailed` follows), unless it is being written already.
    fn cancel(&mut self) {}
    /// A thumbnail to fetch (an `Mtm2Event::Thumb` follows when it can be read).
    fn thumb(&mut self, url: &str);
    /// What happened since the last call.
    fn poll(&mut self) -> Vec<Mtm2Event>;
    /// Installed items by kind and id, with the SHA-256 of what was installed.
    fn installed(&self) -> HashMap<(Kind, i64), String>;
}

/// The tab's state.
pub struct Mtm2Browser {
    host: Box<dyn Mtm2Host>,
    kind: Kind,
    view: Browse,
    shown: usize,
    catalogs: HashMap<Kind, Arc<Catalog>>,
    loading: Option<Kind>,
    status: String,
    /// The item being installed (one at a time, as CP4).
    busy: Option<(Kind, i64)>,
    installed: HashMap<(Kind, i64), String>,
    thumbs: HashMap<String, TextureHandle>,
    asked: std::collections::HashSet<String>,
    /// Thumbnails asked for and not yet back.
    pending: usize,
    /// Something was installed since the manager opened: closing it mounts again.
    pub changed: bool,
}

impl Mtm2Browser {
    pub fn new(host: Box<dyn Mtm2Host>) -> Mtm2Browser {
        let installed = host.installed();
        Mtm2Browser {
            host,
            kind: Kind::Track,
            view: Browse::default(),
            shown: PAGE,
            catalogs: HashMap::new(),
            loading: None,
            status: String::new(),
            busy: None,
            installed,
            thumbs: HashMap::new(),
            asked: Default::default(),
            pending: 0,
            changed: false,
        }
    }

    /// The POD manager opens: the lobby may have installed something since.
    pub fn opened(&mut self) {
        self.installed = self.host.installed();
    }

    pub fn busy(&self) -> bool {
        self.busy.is_some()
    }

    fn load(&mut self, t: &Tr, force: bool) {
        self.loading = Some(self.kind);
        self.status = t.s("Getting the list from mtm2.com");
        self.host.load_catalog(self.kind, force);
    }

    fn take_events(&mut self, ctx: &Context, t: &Tr) {
        for e in self.host.poll() {
            match e {
                Mtm2Event::Catalog { kind, catalog, stale, note } => {
                    self.catalogs.insert(kind, catalog);
                    if self.loading == Some(kind) {
                        self.loading = None;
                        self.status = if stale { note.map(|n| t.s(&n)).unwrap_or_else(|| t.s("mtm2.com did not answer - this is the list from the last visit.")) } else { String::new() };
                    }
                }
                Mtm2Event::CatalogFailed { kind, message } => {
                    if self.loading == Some(kind) {
                        self.loading = None;
                    }
                    self.status = t.s(&message);
                }
                Mtm2Event::Progress { kind, id, done, total } => {
                    let name = self.name_of(kind, id);
                    self.status = if total > 0 {
                        t.a("Downloading <<1>> - <<2>>% (<<3>> of <<4>>)", &[&name, &(done * 100 / total.max(1)).to_string(), &size_text(done), &size_text(total)])
                    } else {
                        t.a("Downloading <<1>> - <<2>>", &[&name, &size_text(done)])
                    };
                }
                Mtm2Event::Checking { .. } => self.status = t.s("Checking the download"),
                Mtm2Event::Installed { kind, id, sha256, pods } => {
                    self.busy = None;
                    self.changed = true;
                    self.installed.insert((kind, id), sha256);
                    self.status = t.a("<<1>> installed: <<2>>.", &[&self.name_of(kind, id), &pods.join(", ")]);
                }
                Mtm2Event::InstallFailed { message, .. } => {
                    self.busy = None;
                    self.status = t.s(&message);
                }
                Mtm2Event::ThumbFailed { .. } => self.pending = self.pending.saturating_sub(1),
                Mtm2Event::Thumb { url, size, rgba } => {
                    self.pending = self.pending.saturating_sub(1);
                    let image = ColorImage::from_rgba_unmultiplied(size, &rgba);
                    let tex = ctx.load_texture(format!("omc-thumb:{url}"), image, TextureOptions::LINEAR);
                    self.thumbs.insert(url, tex);
                }
            }
        }
    }

    fn name_of(&self, kind: Kind, id: i64) -> String {
        self.catalogs.get(&kind).and_then(|c| c.items.iter().find(|i| i.id == id)).map(|i| i.name.clone()).unwrap_or_default()
    }

    /// The tab, in the manager's window. `root`: the game folder, where downloads go (none: Download is greyed).
    pub fn show(&mut self, ui: &mut egui::Ui, t: &Tr, root: Option<&str>) {
        self.take_events(ui.ctx(), t);
        if !self.catalogs.contains_key(&self.kind) && self.loading.is_none() && self.status.is_empty() {
            self.load(t, false);
        }
        if self.busy.is_some() || self.loading.is_some() || self.pending > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.horizontal_wrapped(|ui| {
            let before = self.kind;
            egui::ComboBox::from_id_salt("omc-mtm2-kind")
                .selected_text(if self.kind == Kind::Track { t.s("Tracks") } else { t.s("Trucks") })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.kind, Kind::Track, t.s("Tracks"));
                    ui.selectable_value(&mut self.kind, Kind::Truck, t.s("Trucks"));
                });
            if self.kind != before {
                self.view.r#type.clear();
                self.shown = PAGE;
                self.status.clear();
            }
            if ui.add(egui::TextEdit::singleline(&mut self.view.query).hint_text(t.s("Search name, maker or POD")).desired_width(200.0)).changed() {
                self.shown = PAGE;
            }
            let types = self.catalogs.get(&self.kind).map(|c| catalog_types(&c.items)).unwrap_or_default();
            egui::ComboBox::from_id_salt("omc-mtm2-type")
                .selected_text(if self.view.r#type.is_empty() { t.s("All types") } else { self.view.r#type.clone() })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.view.r#type, String::new(), t.s("All types"));
                    for ty in types {
                        ui.selectable_value(&mut self.view.r#type, ty.clone(), ty);
                    }
                });
            let sort_name = |s: Sort| match s {
                Sort::Newest => t.s("Newest"),
                Sort::Downloads => t.s("Most downloaded"),
                Sort::Name => t.s("Name"),
                Sort::Maker => t.s("Maker"),
            };
            egui::ComboBox::from_id_salt("omc-mtm2-sort").selected_text(sort_name(self.view.sort)).show_ui(ui, |ui| {
                for s in [Sort::Newest, Sort::Downloads, Sort::Name, Sort::Maker] {
                    ui.selectable_value(&mut self.view.sort, s, sort_name(s));
                }
            });
            ui.checkbox(&mut self.view.installable, t.s("Installable only"));
            if ui.button(t.s("Refresh")).on_hover_text(t.s("Ask mtm2.com for its newest list")).clicked() {
                self.load(t, true);
            }
        });
        muted(ui, &self.status);
        let Some(catalog) = self.catalogs.get(&self.kind).cloned() else { return };
        let rows = browse(&catalog.items, &self.view, SUPPORTED_MINBUILD);
        ui.weak(t.a("<<1>> of <<2>>", &[&rows.len().to_string(), &catalog.items.len().to_string()]));
        let mut install: Option<CatalogItem> = None;
        let body_h = (ui.available_height() - 8.0).max(80.0);
        // Name and maker cut to a share of the width (the whole text on hover), so a long one does not widen the
        // window past its title bar; the list scrolls sideways only when the window is narrower than the rest.
        let width = ui.available_width();
        let (name_w, maker_w) = ((width * 0.30).max(120.0), (width * 0.18).max(90.0));
        let cut = |ui: &mut egui::Ui, text: &str, w: f32, hover: String| {
            ui.scope(|ui| {
                ui.set_max_width(w);
                ui.add(egui::Label::new(text).truncate()).on_hover_text(hover);
            });
        };
        egui::ScrollArea::both().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
            egui::Grid::new("omc-mtm2-list").striped(true).num_columns(8).show(ui, |ui| {
                for h in ["", "Name", "Maker", "Type", "Date", "Downloads", "Size", ""] {
                    ui.strong(if h.is_empty() { String::new() } else { t.s(h) });
                }
                ui.end_row();
                for &i in rows.iter().take(self.shown) {
                    let item = &catalog.items[i];
                    match self.thumbs.get(&item.thumb) {
                        Some(tex) => {
                            ui.add(egui::Image::new(tex).fit_to_exact_size(egui::vec2(64.0, 48.0)));
                        }
                        None => {
                            let (rect, response) = ui.allocate_exact_size(egui::vec2(64.0, 48.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 3.0, egui::Color32::from_black_alpha(48));
                            // Fetched once it is on screen.
                            if !item.thumb.is_empty() && ui.is_rect_visible(response.rect) && self.asked.insert(item.thumb.clone()) {
                                self.pending += 1;
                                self.host.thumb(&item.thumb);
                            }
                        }
                    }
                    let pods = if item.pods.is_empty() { item.name.clone() } else { format!("{}\n{}", item.name, item.pods.join(", ")) };
                    cut(ui, &item.name, name_w, pods);
                    cut(ui, &item.maker, maker_w, item.maker.clone());
                    ui.label(&item.r#type);
                    ui.label(&item.date);
                    ui.label(item.downloads.to_string());
                    ui.label(item.size.map(size_text).unwrap_or_default());
                    ui.horizontal(|ui| match install_verdict(item, SUPPORTED_MINBUILD) {
                        Err(why) => {
                            ui.weak(t.s("Not here")).on_hover_text(t.s(why));
                            ui.hyperlink_to(t.s("Open on mtm2.com"), if item.page.is_empty() { &item.url } else { &item.page });
                        }
                        Ok(()) => {
                            let kind = item.kind.unwrap_or(self.kind);
                            let have = self.installed.get(&(kind, item.id));
                            let current = have.is_some_and(|s| *s == item.sha256);
                            let label = if current { t.s("Installed") } else if have.is_some() { t.s("Update") } else { t.s("Download") };
                            let enabled = !current && self.busy.is_none() && root.is_some();
                            let hint = if root.is_none() { t.s("Choose the game folder first (Options, Data)") } else { t.s("Not installed. Download gets it and switches it on.") };
                            if ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(hint).clicked() {
                                install = Some(item.clone());
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            if rows.len() > self.shown && ui.button(t.s("Show more")).clicked() {
                self.shown += PAGE;
            }
        });
        if let (Some(item), Some(root)) = (install, root) {
            self.busy = Some((item.kind.unwrap_or(self.kind), item.id));
            self.status = t.a("Downloading <<1>>", &[&item.name]);
            self.host.install(item, root.to_string());
        }
    }
}

/// A size as the browser shows it: KB under a megabyte, else MB with one decimal.
pub fn size_text(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{} KB", (bytes as f64 / 1024.0).round().max(1.0))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_the_browser_shows_them() {
        assert_eq!(size_text(100), "1 KB");
        assert_eq!(size_text(423_806), "414 KB");
        assert_eq!(size_text(3_011_100), "2.9 MB");
    }
}
