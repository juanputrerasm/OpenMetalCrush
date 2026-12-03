//! The POD manager. Ports OpenMTM2 `src/ui/pod-manager.js` (and `src/ui/pod-refresh.js`'s rule: a change takes effect
//! when the dialog closes, and the screen underneath reads the fresh catalogue, `PanelAction::Remount`).
//!
//! Every archive mounted, in mount order, with the game it was read as and where it came from. Archives are added from
//! any game without that game being installed, removed again, and moved: among archives of one game, a file is taken
//! from the first that has it. On the desktop nothing is copied: an added archive is mounted where it lies and only
//! its path is stored (`omc_rules::mounts`); removing one forgets the path and leaves the file alone. One of the
//! install's is unmounted until Reload POD.INI; the ones OpenMTM2 needs stay. ZIP and 4x4 Evolution Lite add-ons are
//! not offered (they would have to be unpacked). The Kpodman lite button (OMC's own, `super::kpodman_lite`) closes it
//! and opens the game folder's `pod.ini` for editing; it opens again when Kpodman lite closes.

use super::widgets::{muted, Tr};
use super::{megabytes, PanelAction, PanelHost, PodRow};
use egui::{Align2, Context, Id};
use omc_rules::mounts::Mounts;
use omc_rules::strings::Strings;

#[derive(Default)]
pub struct PodManager {
    open: bool,
    mounts: Mounts,
    rows: Vec<PodRow>,
    changed: bool,
    status: String,
    out: Vec<PanelAction>,
}

impl PodManager {
    pub fn new() -> PodManager {
        PodManager::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open on the live mount list (`openPodManager`).
    pub fn open(&mut self, mounts: &Mounts, host: &mut dyn PanelHost) {
        self.open = true;
        self.mounts = mounts.clone();
        self.changed = false;
        self.status.clear();
        self.rows = host.pod_rows(&self.mounts);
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
        if self.changed {
            self.out.push(PanelAction::Remount);
        }
        self.out.push(PanelAction::Closed);
    }

    /// Add PODs: archives picked by hand, each read for its game.
    fn add(&mut self, t: &Tr, host: &mut dyn PanelHost) {
        let picked = host.pick_open(&t.s("Add PODs"), &[("POD archives", &["pod", "POD", "epd", "EPD"])], true);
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
        let failed: Vec<&str> = done.added.iter().filter(|n| !self.rows.iter().any(|r| &r.name == *n)).map(String::as_str).collect();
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
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close();
            return std::mem::take(&mut self.out);
        }
        let screen = ctx.content_rect();
        let size = egui::vec2((screen.width() - 32.0).clamp(320.0, 900.0), (screen.height() - 32.0).clamp(240.0, 560.0));
        let mut action: Option<(usize, i32)> = None;
        let mut remove: Option<usize> = None;
        egui::Window::new(t.s("POD manager"))
            .id(Id::unique("omc-pod-manager"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                muted(ui, &t.s("Mounted archives, first mounted first: among archives of one game, a file is taken from the first that has it."));
                let body_h = (ui.available_height() - 40.0).max(80.0);
                egui::ScrollArea::both().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("omc-pod-list").striped(true).num_columns(10).show(ui, |ui| {
                        for h in ["#", "Archive", "Game", "From", "Format", "Files", "Tracks", "Trucks", "Size", ""] {
                            ui.strong(if h.is_empty() { String::new() } else { t.s(h) });
                        }
                        ui.end_row();
                        let n = self.rows.len();
                        for (i, pod) in self.rows.iter().enumerate() {
                            ui.label((i + 1).to_string());
                            ui.label(&pod.name);
                            ui.label(pod.game.as_deref().unwrap_or("?"));
                            ui.label(t.s(&pod.source));
                            ui.label(pod.format.to_uppercase());
                            ui.label(pod.entries.to_string());
                            ui.label(pod.tracks.to_string());
                            ui.label(pod.trucks.to_string());
                            ui.label(megabytes(pod.size));
                            ui.horizontal(|ui| {
                                if ui.add_enabled(i > 0, egui::Button::new(t.s("Up"))).on_hover_text(t.s("Mount earlier")).clicked() {
                                    action = Some((i, -1));
                                }
                                if ui.add_enabled(i + 1 < n, egui::Button::new(t.s("Down"))).on_hover_text(t.s("Mount later")).clicked() {
                                    action = Some((i, 1));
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
                            ui.end_row();
                        }
                    });
                });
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
            });
        if let Some((i, by)) = action {
            let mut keys: Vec<String> = self.rows.iter().map(|r| r.key.clone()).collect();
            keys.swap(i, (i as i32 + by) as usize);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{FileFilter, GameFolder, InstallCheck};
    use omc_rules::graphics::Hardware;
    use omc_rules::settings::Settings;
    use std::path::{Path, PathBuf};

    struct Host;

    impl PanelHost for Host {
        fn exe_version(&self) -> Option<String> {
            None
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
}
