//! Setup, the first screen of a new player: the language, the graphics, and the Monster Truck Madness 2 folder. Ports
//! OpenMTM2 `src/ui/screens/install.js` for the desktop: the folder is picked (a native dialog, or its path typed) and
//! mounted in place through its `POD.INI`; nothing is copied, so the browser's other ways in (a disc image or ZIP
//! unpacked into storage, the trial downloaded into it) and the storage estimate are not here, nor its legal notice.
//! Also opened again to change the folder.

use super::widgets::{combo, muted, row, Tr};
use super::{InstallCheck, PanelAction, PanelHost};
use egui::{Align2, Context, Id};
use omc_rules::settings::{apply_setup_graphics, detect_language, language_of, setup_graphics_of, Settings, SetupGraphics, LANGUAGES};
use omc_rules::strings::Strings;
use std::path::PathBuf;

#[derive(Default)]
pub struct InstallPanel {
    open: bool,
    settings: Settings,
    path: String,
    check: Option<InstallCheck>,
    first_start: bool,
    out: Vec<PanelAction>,
}

impl InstallPanel {
    pub fn new() -> InstallPanel {
        InstallPanel::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open on the live settings. A first start (`first_start`: nothing saved yet) takes the system's language and the
    /// enhanced graphics until the player picks otherwise; `system_languages` are the system's preferred tags. A
    /// required archive found missing at launch is said at once (`requiredMissing`).
    pub fn open(&mut self, live: &Settings, first_start: bool, system_languages: &[String], problem: Option<String>) {
        self.open = true;
        self.first_start = first_start;
        self.settings = live.clone();
        if self.settings.language.is_none() {
            self.settings.language = Some(detect_language(system_languages).into());
        }
        if first_start {
            apply_setup_graphics(&mut self.settings, SetupGraphics::Enhanced);
        }
        self.path = live.mounts.folder.clone().unwrap_or_default();
        self.check = problem.map(|message| InstallCheck { message, ..Default::default() });
    }

    /// The settings as Setup has them (the language and graphics picked), for the app to keep while Setup is shown.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn show(&mut self, ctx: &Context, strings: &Strings, product: &str, host: &mut dyn PanelHost) -> Vec<PanelAction> {
        if !self.open {
            return std::mem::take(&mut self.out);
        }
        let t = Tr(strings);
        egui::Window::new(t.a("Welcome to <<1>>", &[product]))
            .id(Id::unique("omc-setup"))
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                muted(ui, &t.s("A fan remake of Monster Truck Madness 2."));
                ui.add_space(6.0);
                let none: Vec<String> = Vec::new();
                let now = language_of(&self.settings, &none);
                let mut lang = LANGUAGES.iter().position(|(id, _)| *id == now).unwrap_or(0);
                let langs: Vec<(usize, String)> = LANGUAGES.iter().enumerate().map(|(i, (_, l))| (i, l.to_string())).collect();
                if row(ui, &t.s("Language"), None, |ui| combo(ui, "setup-language", &mut lang, &langs)) {
                    self.settings.language = Some(LANGUAGES[lang].0.into());
                    self.out.push(PanelAction::Use(Box::new(self.settings.clone())));
                }
                let mut graphics = setup_graphics_of(&self.settings);
                let choices = [(SetupGraphics::Standard, t.s("Standard")), (SetupGraphics::Enhanced, t.s("Enhanced"))];
                if row(ui, &t.s("Graphics"), None, |ui| combo(ui, "setup-graphics", &mut graphics, &choices)) {
                    apply_setup_graphics(&mut self.settings, graphics);
                    self.out.push(PanelAction::Use(Box::new(self.settings.clone())));
                }
                muted(ui, &t.s("Enhanced uses every visual improvement. Standard keeps the game's own look and runs on any computer. Both can be fine-tuned later in Options."));
                ui.add_space(8.0);
                ui.strong(t.s("Have the game?"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.path).hint_text(t.s("The folder that holds POD.INI")).desired_width(340.0));
                    if ui.button(t.s("Choose MTM2 folder")).clicked() {
                        if let Some(p) = host.pick_folder(&t.s("Choose MTM2 folder")) {
                            self.path = p.to_string_lossy().into_owned();
                            self.check = None;
                        }
                    }
                });
                muted(ui, &t.s("Use only files from a copy of the game you own. Nothing is copied: the game is read where it is installed."));
                let path = self.path.trim().to_string();
                if !path.is_empty() && self.check.is_none() {
                    self.check = Some(host.inspect_install(&PathBuf::from(&path)));
                }
                if let Some(c) = &self.check {
                    let text = egui::RichText::new(t.s(&c.message));
                    ui.label(if c.ok { text } else { text.color(ui.visuals().error_fg_color) });
                }
                ui.add_space(6.0);
                let ok = self.check.as_ref().is_some_and(|c| c.ok);
                ui.horizontal(|ui| {
                    if ui.add_enabled(ok && !path.is_empty(), egui::Button::new(t.s("Play"))).clicked() {
                        let mut s = self.settings.clone();
                        s.mounts.set_folder(Some(path.clone()));
                        self.out.push(PanelAction::SetMounts(s.mounts.clone()));
                        self.out.push(PanelAction::Use(Box::new(s)));
                        self.out.push(PanelAction::Remount);
                        self.open = false;
                        self.out.push(PanelAction::Closed);
                    }
                    if !self.first_start && ui.button(t.s("Cancel")).clicked() {
                        self.open = false;
                        self.out.push(PanelAction::Closed);
                    }
                });
            });
        // A typed path is looked at again once it changes.
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Key { key: egui::Key::Backspace | egui::Key::Delete, .. }))) {
            self.check = None;
        }
        std::mem::take(&mut self.out)
    }
}
