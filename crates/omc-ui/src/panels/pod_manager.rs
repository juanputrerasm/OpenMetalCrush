//! The POD manager. Ports OpenMTM2 `src/ui/pod-manager.js` (and `src/ui/pod-refresh.js`'s rule: a change takes effect
//! when the dialog closes, and the screen underneath reads the fresh catalogue, `PanelAction::Remount`).
//!
//! Every archive mounted, in mount order, with the game it was read as and where it came from. Archives are added from
//! any game without that game being installed, removed again, and moved: among archives of one game, a file is taken
//! from the first that has it. A row is dragged to its place, or moved with Up and Down. On the desktop nothing is copied: an added archive is mounted where it lies and only
//! its path is stored (`omc_rules::mounts`); removing one forgets the path and leaves the file alone. One of the
//! install's is unmounted until Reload POD.INI; the ones OpenMTM2 needs stay. ZIP and 4x4 Evolution Lite add-ons are
//! not offered (they would have to be unpacked). The Kpodman lite button (OMC's own, `super::kpodman_lite`) closes it
//! and opens the game folder's `pod.ini` for editing; it opens again when Kpodman lite closes.
//!
//! From OpenMTM2 v0.8.0: POD files dropped on the window are added (on the menus they open the manager, `add_dropped`);
//! mtm2.com's tracks and trucks are on the mtm2.com tab (`super::mtm2_browser`).

use super::mtm2_browser::{Mtm2Browser, Mtm2Host};
use super::widgets::{muted, Tr};
use super::{megabytes, PanelAction, PanelHost, PodRow};
use super::options::{HeightDrag, OPTIONS_GRIP_HEIGHT, menu_width, options_height_limits, resize_height};
use egui::{Align2, Context, Id};
use omc_rules::mounts::Mounts;
use omc_rules::strings::Strings;

/// A file the manager takes (`ADDABLE`, without OpenMTM2's ZIP and `.LTE`, which are not offered here).
pub fn addable(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pod") || e.eq_ignore_ascii_case("epd"))
}

#[derive(Default)]
pub struct PodManager {
    open: bool,
    other_columns: Option<f32>,
    height: Option<f32>,
    drag: Option<HeightDrag>,
    #[cfg(test)]
    overflow: f32,
    /// The mtm2.com tab is shown (Community Patch 4 beta 0.55's Pod Manager, `super::mtm2_browser`).
    on_mtm2: bool,
    /// The mtm2.com tab, when the app gave it its downloads service (`with_mtm2`).
    mtm2: Option<Mtm2Browser>,
    mounts: Mounts,
    rows: Vec<PodRow>,
    changed: bool,
    status: String,
    /// The row being dragged to another place.
    dragged: Option<usize>,
    out: Vec<PanelAction>,
}

/// `keys` with the one at `from` put down at `gap`, the space before that row (`keys.len()`: after the last); none when
/// it stays where it is (`movedKeys`).
fn moved_keys(keys: &[String], from: usize, gap: usize) -> Option<Vec<String>> {
    let gap = gap.min(keys.len());
    if from >= keys.len() || gap == from || gap == from + 1 {
        return None;
    }
    let mut out = keys.to_vec();
    let key = out.remove(from);
    out.insert(if gap > from { gap - 1 } else { gap }, key);
    Some(out)
}

impl PodManager {
    pub fn new() -> PodManager {
        PodManager::default()
    }

    /// With the mtm2.com tab, over the app's downloads service.
    pub fn with_mtm2(mut self, host: Box<dyn Mtm2Host>) -> PodManager {
        self.mtm2 = Some(Mtm2Browser::new(host));
        self
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open_at_height(&mut self, height: u32, mounts: &Mounts, host: &mut dyn PanelHost) {
        self.height = Some(height as f32);
        self.open(mounts, host);
    }

    fn grip(&mut self, ui: &mut egui::Ui, height: f32, limits: (f32, f32)) {
        ui.add_space((ui.available_height() - OPTIONS_GRIP_HEIGHT).max(0.0));
        if !resize_height(ui, Id::unique("omc-pod-height-grip"), &mut self.drag, height, limits, false) {
            if let Some(drag) = self.drag.take() {
                if (drag.start - drag.height).abs() >= 1.0 {
                    self.height = Some(drag.height);
                    self.out.push(PanelAction::SetPodHeight(drag.height as u32));
                }
            }
        }
    }

    /// Open on the live mount list (`openPodManager`).
    pub fn open(&mut self, mounts: &Mounts, host: &mut dyn PanelHost) {
        self.open = true;
        self.drag = None;
        self.mounts = mounts.clone();
        self.changed = false;
        self.status.clear();
        self.rows = host.pod_rows(&self.mounts);
        if let Some(m) = self.mtm2.as_mut() {
            m.opened();
        }
    }

    /// One change: stored at once, listed again.
    fn changed_to(&mut self, mounts: Mounts, host: &mut dyn PanelHost) {
        self.mounts = mounts;
        self.changed = true;
        self.out.push(PanelAction::SetMounts(self.mounts.clone()));
        self.rows = host.pod_rows(&self.mounts);
    }

    fn close(&mut self) {
        self.open = false;
        // What the mtm2.com tab installed is in pod.ini now: mounted again like any other change.
        if let Some(m) = self.mtm2.as_mut() {
            self.changed |= std::mem::take(&mut m.changed);
        }
        if self.changed {
            self.out.push(PanelAction::Remount);
        }
        self.out.push(PanelAction::Closed);
    }

    /// Add PODs: archives picked by hand, each read for its game.
    fn add(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let picked = host.pick_open(&t.s("Add PODs"), &[("POD archives", &["pod", "POD", "epd", "EPD"])], true);
        self.add_paths(t, &picked, host);
    }

    /// Files dropped on the window (`installPodDrop`): the POD and EPD files among them added, the manager opened on
    /// `mounts` first when it is closed.
    pub fn add_dropped(&mut self, paths: &[std::path::PathBuf], mounts: &Mounts, strings: &Strings, host: &mut dyn PanelHost) {
        let picked: Vec<std::path::PathBuf> = paths.iter().filter(|p| addable(p)).cloned().collect();
        if picked.is_empty() {
            return;
        }
        if !self.open {
            self.open(mounts, host);
        }
        self.add_paths(&Tr(strings), &picked, host);
    }

    fn add_paths(&mut self, t: &Tr, picked: &[std::path::PathBuf], host: &mut dyn PanelHost) {
        if picked.is_empty() {
            return;
        }
        let files: Vec<(String, String, Option<String>)> = picked
            .iter()
            .map(|p| (p.file_name().map(|n| n.to_string_lossy().to_uppercase()).unwrap_or_default(), p.to_string_lossy().into_owned(), host.file_game(p)))
            .collect();
        let mut mounts = self.mounts.clone();
        let done = mounts.add_pods(&files);
        let mut said = vec![t.a("<<1>> added", &[&(done.added.len() - done.replaced.len()).to_string()])];
        if !done.replaced.is_empty() {
            said.push(t.a("<<1>> read again (<<2>>)", &[&done.replaced.len().to_string(), &done.replaced.join(", ")]));
        }
        self.changed_to(mounts, host);
        // An archive that does not open is left out of the list: say so.
        let failed: Vec<&str> = done.added.iter().filter(|n| !self.rows.iter().any(|r| !r.missing && &r.name == *n)).map(String::as_str).collect();
        if !failed.is_empty() {
            said.push(t.a("<<1>> could not be read", &[&failed.join(", ")]));
        }
        self.status = format!("{}.", said.join(", "));
    }

    pub fn show(&mut self, ctx: &Context, strings: &Strings, host: &mut dyn PanelHost) -> Vec<PanelAction> {
        if !self.open {
            return std::mem::take(&mut self.out);
        }
        let t = Tr(strings);
        let downloading = self.mtm2.as_ref().is_some_and(Mtm2Browser::busy);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !downloading {
            self.close();
            return std::mem::take(&mut self.out);
        }
        let screen = ctx.content_rect();
        // The row to move, and the space it goes to (`moved_keys`).
        let mut action: Option<(usize, usize)> = None;
        let limits = options_height_limits(screen.height());
        let height = self.drag.map_or(self.height.unwrap_or(omc_rules::settings::OPTIONS_DEFAULT_HEIGHT as f32), |drag| drag.height);
        let size = egui::vec2(menu_width(ctx), height.clamp(limits.0, limits.1));
        let mut remove: Option<usize> = None;
        egui::Window::new(t.s("POD manager"))
            .id(Id::unique("omc-pod-manager"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .movable(true)
            .constrain(true)
            .pivot(Align2::LEFT_TOP)
            .default_pos(screen.center() - size * 0.5)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if self.mtm2.is_some() {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.on_mtm2, false, t.s("Mounted"));
                        ui.selectable_value(&mut self.on_mtm2, true, t.s("mtm2.com"));
                    });
                }
                if self.on_mtm2 {
                    if let Some(m) = self.mtm2.as_mut() {
                        let body_h = (ui.available_height() - 40.0 - OPTIONS_GRIP_HEIGHT).max(80.0);
                        ui.allocate_ui(egui::vec2(ui.available_width(), body_h), |ui| m.show(ui, &t, self.mounts.folder.as_deref()));
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!downloading, egui::Button::new(t.s("Close"))).clicked() {
                                self.close();
                            }
                        });
                    });
                    self.grip(ui, size.y, limits);
                    return;
                }
                muted(ui, &t.s("Mounted archives, first mounted first: among archives of one game, a file is taken from the first that has it. Drag a row to move it."));
                let body_h = (ui.available_height() - 40.0 - OPTIONS_GRIP_HEIGHT).max(80.0);
                // Measure the actual columns, including translated labels and actions.
                // Give Archive everything left except a small scrollbar gutter.
                let archive_w = (ui.available_width() - self.other_columns.unwrap_or(720.0) - 14.0).max(116.0);
                let source_w = 118.0;
                let mut archive_left = 0.0;
                let mut game_left = 0.0;
                let mut right = 0.0_f32;
                let cell = |ui: &mut egui::Ui, text: egui::RichText, width: f32, hint: &str| {
                    ui.scope(|ui| {
                        ui.set_max_width(width);
                        ui.add(egui::Label::new(text).truncate()).on_hover_text(hint);
                    });
                };
                let _table = egui::ScrollArea::both().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                    let mut places: Vec<egui::Rect> = Vec::new();
                    egui::Grid::new("omc-pod-list").striped(true).num_columns(10).show(ui, |ui| {
                        for h in ["#", "Archive", "Game", "From", "Format", "Files", "Tracks", "Trucks", "Size", ""] {
                            let label = if h.is_empty() { String::new() } else { t.s(h) };
                            if h == "Archive" {
                                archive_left = ui.scope(|ui| {
                                    ui.set_min_width(archive_w);
                                    ui.strong(label);
                                }).response.rect.left();
                            } else {
                                let header = ui.strong(label);
                                if h == "Game" {
                                    game_left = header.rect.left();
                                }
                            }
                        }
                        ui.end_row();
                        // The listed archives whose files are not there come last, shown as missing (user 2026-12-18).
                        let n = self.rows.iter().filter(|r| !r.missing).count();
                        for (i, pod) in self.rows.iter().enumerate() {
                            if pod.missing {
                                let red = egui::Color32::from_rgb(230, 90, 80);
                                ui.label("-");
                                cell(ui, egui::RichText::new(&pod.name).color(red), archive_w, &pod.name);
                                ui.label("");
                                cell(ui, egui::RichText::new(t.s(&pod.source)), source_w, &t.s(&pod.source));
                                ui.colored_label(red, t.s("Missing")).on_hover_text(t.s("Listed, but the file is not there: nothing of it is mounted"));
                                for _ in 0..4 {
                                    ui.label("");
                                }
                                let actions = ui.horizontal(|ui| {
                                    if pod.removable && ui.button(t.s("Remove")).on_hover_text(t.s("Take it out of the list")).clicked() {
                                        remove = Some(i);
                                    }
                                });
                                right = right.max(actions.response.rect.right());
                                ui.end_row();
                                continue;
                            }
                            let start = ui.label((i + 1).to_string()).rect;
                            cell(ui, egui::RichText::new(&pod.name), archive_w, &pod.name);
                            ui.label(pod.game.as_deref().unwrap_or("?"));
                            cell(ui, egui::RichText::new(t.s(&pod.source)), source_w, &t.s(&pod.source));
                            ui.label(pod.format.to_uppercase());
                            ui.label(pod.entries.to_string());
                            ui.label(pod.tracks.to_string());
                            ui.label(pod.trucks.to_string());
                            let end = ui.label(megabytes(pod.size)).rect;
                            places.push(start.union(end).expand(2.0));
                            let actions = ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, egui::Button::new(t.s("Up"))).on_hover_text(t.s("Mount earlier")).clicked() {
                                    action = Some((i, i - 1));
                                }
                                if ui.add_enabled(i + 1 < n, egui::Button::new(t.s("Down"))).on_hover_text(t.s("Mount later")).clicked() {
                                    action = Some((i, i + 2));
                                }
                                if pod.removable {
                                    let hint = if pod.install {
                                        t.s("Unmount it: Reload POD.INI (Options, Data) mounts it again")
                                    } else {
                                        t.s("Take it out of the list: the file stays where it is")
                                    };
                                    if ui.button(t.s("Remove")).on_hover_text(hint).clicked() {
                                        remove = Some(i);
                                    }
                                } else if pod.install {
                                    ui.weak(t.s("Required")).on_hover_text(t.s("OpenMTM2 needs this archive to run"));
                                }
                            });
                            right = right.max(actions.response.rect.right());
                            ui.end_row();
                        }
                    });
                    if let Some(moved) = drag_rows(ui, &places, &mut self.dragged) {
                        action = Some(moved);
                    }
                });
                if right > game_left && game_left > archive_left {
                    let used = right - _table.inner_rect.left() + _table.state.clamped_offset().x;
                    let measured = used - (game_left - archive_left) + ui.spacing().item_spacing.x;
                    if self.other_columns.is_none_or(|prev| (prev - measured).abs() > 1.0) {
                        self.other_columns = Some(measured);
                        ctx.request_repaint();
                    }
                }
                #[cfg(test)]
                { self.overflow = _table.content_size.x - _table.inner_rect.width(); }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.weak(&self.status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t.s("Close")).clicked() {
                            self.close();
                        }
                        if ui.button(t.s("Add PODs")).on_hover_text(t.s("Add POD files from any game: each is mounted where it is, nothing is copied")).clicked() {
                            self.add(&t, host);
                        }
                        // OMC's own: the game folder's pod.ini edited as KPodman edits it (`kpodman_lite`).
                        if ui.button("Kpodman lite").on_hover_text(t.s("Edit the game folder's pod.ini: which PODs it mounts, in what order")).clicked() {
                            self.close();
                            self.out.push(PanelAction::KpodmanLite);
                        }
                    });
                });
                self.grip(ui, size.y, limits);
            });
        let keys: Vec<String> = self.rows.iter().filter(|r| !r.missing).map(|r| r.key.clone()).collect();
        if let Some(keys) = action.and_then(|(from, gap)| moved_keys(&keys, from, gap)) {
            let mut mounts = self.mounts.clone();
            mounts.set_order(keys);
            self.status.clear();
            self.changed_to(mounts, host);
        }
        if let Some(i) = remove {
            let pod = self.rows[i].clone();
            let mut mounts = self.mounts.clone();
            match mounts.remove(&pod.key) {
                Ok(()) => {
                    self.status = if pod.install { t.a("<<1>> removed until Reload POD.INI.", &[&pod.name]) } else { t.a("<<1>> removed.", &[&pod.name]) };
                    self.changed_to(mounts, host);
                }
                Err(e) => self.status = t.s(&e),
            }
        }
        std::mem::take(&mut self.out)
    }
}

/// The rows of the list, at `places`, dragged up and down: a line shows where the one held goes, and the list scrolls
/// when it is held at an end. Its row and the space it was put down in, once let go.
fn drag_rows(ui: &mut egui::Ui, places: &[egui::Rect], dragged: &mut Option<usize>) -> Option<(usize, usize)> {
    let mut done = None;
    for (i, place) in places.iter().enumerate() {
        let row = ui.interact(*place, ui.scope_id().with(("pod-row", i)), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
        if row.drag_started() {
            *dragged = Some(i);
        }
    }
    let from = dragged.filter(|&i| i < places.len())?;
    let Some(at) = ui.ctx().pointer_interact_pos() else {
        *dragged = None;
        return None;
    };
    let gap = places.iter().filter(|p| p.center().y < at.y).count();
    if ui.input(|i| i.pointer.any_released()) {
        *dragged = None;
        done = Some((from, gap));
    } else if !ui.input(|i| i.pointer.any_down()) {
        *dragged = None;
    } else {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let accent = ui.visuals().selection.bg_fill;
        ui.painter().rect_filled(places[from], 2.0, accent.gamma_multiply(0.35));
        if gap != from && gap != from + 1 {
            let y = if gap == places.len() { places[gap - 1].bottom() } else { places[gap].top() };
            ui.painter().hline(places[from].x_range(), y, egui::Stroke::new(2.0, ui.visuals().warn_fg_color));
        }
        let view = ui.clip_rect();
        let pull = (view.top() + 24.0 - at.y).max(0.0) - (at.y - view.bottom() + 24.0).max(0.0);
        if pull != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, pull.clamp(-24.0, 24.0) * 0.4));
            ui.ctx().request_repaint();
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_archive_goes_to_the_space_it_is_dropped_in() {
        let keys: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(moved_keys(&keys, 3, 0).unwrap(), ["d", "a", "b", "c"]);
        assert_eq!(moved_keys(&keys, 0, 4).unwrap(), ["b", "c", "d", "a"]);
        assert_eq!(moved_keys(&keys, 1, 3).unwrap(), ["a", "c", "b", "d"]);
        assert!(moved_keys(&keys, 1, 1).is_none() && moved_keys(&keys, 1, 2).is_none());
    }
    use crate::panels::{FileFilter, GameFolder, InstallCheck};
    use omc_rules::graphics::Hardware;
    use omc_rules::settings::Settings;
    use std::path::{Path, PathBuf};

    struct Host;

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
            vec![PathBuf::from("/x/addon.pod")]
        }
        fn pick_save(&mut self, _: &str, _: &str, _: &[FileFilter<'_>]) -> Option<PathBuf> {
            None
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
            InstallCheck::default()
        }
        fn inspect_game_folder(&mut self, _: &Path) -> Result<GameFolder, String> {
            Err(String::new())
        }
        fn file_game(&mut self, _: &Path) -> Option<String> {
            Some("MTM2".into())
        }
        /// Every add-on listed as it is stored, behind one required install archive.
        fn pod_rows(&mut self, mounts: &Mounts) -> Vec<PodRow> {
            let mut rows = vec![PodRow { key: "install:UI.POD".into(), name: "UI.POD".into(), install: true, ..Default::default() }];
            rows.extend(mounts.addons.iter().map(|a| PodRow { key: a.key.clone(), name: a.name.clone(), removable: true, ..Default::default() }));
            rows
        }
    }

    #[test]
    fn an_added_pod_is_stored_by_path_and_closing_remounts() {
        let mut m = PodManager::new();
        m.open(&Mounts::default(), &mut Host);
        m.add(&Tr(&Strings::default()), &mut Host);
        assert_eq!(m.status, "1 added.");
        assert_eq!(m.mounts.addons[0].path, "/x/addon.pod");
        assert_eq!(m.mounts.addons[0].game.as_deref(), Some("MTM2"));
        assert!(matches!(&m.out[0], PanelAction::SetMounts(s) if s.addons.len() == 1));
        let ctx = Context::default();
        crate::panels::test_pass(&ctx, |ctx| {
            m.show(ctx, &Strings::default(), &mut Host);
        });
        m.close();
        assert_eq!(m.out[m.out.len() - 2..], [PanelAction::Remount, PanelAction::Closed]);
    }

    #[test]
    fn pod_manager_moves_and_resizes_only_vertically() {
        let ctx = Context::default();
        let mut m = PodManager::new();
        m.open_at_height(600, &Mounts::default(), &mut Host);
        let mut saved = Vec::new();
        let mut pass = |events| {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
            let raw = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            ctx.run_pass(raw, |ctx| {
                saved.extend(m.show(ctx, &Strings::default(), &mut Host));
            }).textures_delta.clear();
            ctx.memory(|mem| mem.area_rect(Id::unique("omc-pod-manager"))).unwrap()
        };
        pass(vec![]);
        let at = pass(vec![]);
        assert_eq!(at.width(), menu_width(&ctx));
        let mut drag = |pos, delta| {
            let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            pass(vec![egui::Event::PointerMoved(pos), button(pos, true)]);
            pass(vec![egui::Event::PointerMoved(pos + delta)]);
            pass(vec![button(pos + delta, false)]);
            pass(vec![])
        };
        let shift = egui::vec2(-140.0, -70.0);
        let moved = drag(at.center_top() + egui::vec2(0.0, 12.0), shift);
        assert!((moved.min - at.min - shift).length() < 2.0, "{at:?} -> {moved:?}");
        let resized = drag(moved.center_bottom() - egui::vec2(0.0, 13.0), egui::vec2(90.0, 100.0));
        assert_eq!(resized.width(), at.width());
        assert!((resized.height() - at.height() - 100.0).abs() < 2.0, "{at:?} -> {resized:?}");
        assert!(saved.contains(&PanelAction::SetPodHeight(700)));
    }

    #[test]
    fn long_paths_fit_the_mounted_table() {
        for (width, install) in [(1024.0, false), (1280.0, false), (1920.0, false), (1920.0, true)] {
            let ctx = Context::default();
            let mut m = PodManager::new();
            m.open(&Mounts::default(), &mut Host);
            m.rows = (0..80).map(|i| PodRow {
                name: format!("{}ALASKA.POD", "LongFolder/".repeat(20)),
                game: Some("EVO2".into()), source: "Long source folder ".repeat(15),
                format: "POD1".into(), entries: 12345, trucks: 112, tracks: 123,
                size: Some(200_000_000), missing: i == 79, removable: true, ..Default::default()
            }).collect();
            if install {
                for row in &mut m.rows {
                    row.name = "ADDONS/MTM2DOTCOM/CHAMPIONSHIP.POD".into();
                    row.source = "Install".into();
                    row.game = Some("MTM2".into());
                    row.missing = false;
                }
            }
            for _ in 0..7 {
                let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0))), ..Default::default() };
                let _ = ctx.run_pass(raw, |ctx| { m.show(ctx, &Strings::default(), &mut Host); }).textures_delta.clear();
            }
            if install {
                let archive = menu_width(&ctx) - m.other_columns.unwrap() - 14.0;
                assert!(archive > 380.0, "archive width {archive}");
            }
            assert!((-23.0..=1.0).contains(&m.overflow), "{width}: {}", m.overflow);
        }
    }

    #[test]
    fn pod_and_epd_files_are_addable() {
        assert!(addable(std::path::Path::new("/a/b.Pod")) && addable(std::path::Path::new("x.EPD")) && !addable(std::path::Path::new("x.zip")));
    }
}
