//! The jukebox dialog (Options, Sound), ported from OpenMTM2 `src/ui/jukebox-dialog.js`: the music of the mounted
//! archives (omc-assets `jukebox_list`), each piece once, in an order the player sets by dragging a row or with Up and
//! Down. Play starts it: it then plays piece after piece in the menus and in races in place of the game's music
//! (omc-audio `jukebox`), until Stop gives the game its music back. A piece unticked is left out. Everything takes
//! effect at once and is kept (game/jukebox.js).
//!
//! The panel does not hold the player: the app hands it what the jukebox is doing each frame (`view`), and the
//! buttons come back as `PanelAction::JukeboxCommand`s for the app to carry out on its mixer.

use super::widgets::{muted, Tr};
use super::PanelAction;
use egui::{Align2, Context, Id};
use omc_rules::jukebox::move_entry;
use omc_rules::strings::Strings;

/// One piece as the list shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JukeboxRow {
    pub id: String,
    /// `STEM.WAV`, `STEM.MOD`.
    pub name: String,
    /// `WAV`, `OGG`, `MP3`, `MOD`.
    pub format: String,
    /// "Menus" and the tracks that play it.
    pub uses: String,
}

/// What the jukebox is doing, for the dialog.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JukeboxView {
    /// The pieces in the player's order.
    pub rows: Vec<JukeboxRow>,
    pub on: bool,
    pub paused: bool,
    pub current: Option<String>,
    pub position: f64,
    pub duration: Option<f64>,
    pub skip: Vec<String>,
}

/// A button of the dialog, for the app's jukebox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JukeboxCommand {
    /// Play this piece, or (None) the list where it was.
    Play(Option<String>),
    Pause,
    Stop,
    Next,
    Previous,
    /// The new order, as ids.
    SetOrder(Vec<String>),
    SetSkipped(String, bool),
}

/// `m:ss`, or `-:--` when unknown (`clock`).
pub fn clock(seconds: Option<f64>) -> String {
    match seconds.filter(|s| s.is_finite()) {
        None => "-:--".into(),
        Some(s) => {
            let s = s.max(0.0).floor() as u64;
            format!("{}:{:02}", s / 60, s % 60)
        }
    }
}

#[derive(Default)]
pub struct JukeboxPanel {
    open: bool,
    /// Set by the app each frame; `None` when there is no install (and so no jukebox).
    pub view: Option<JukeboxView>,
    dragging: Option<usize>,
}

impl JukeboxPanel {
    pub fn new() -> JukeboxPanel {
        JukeboxPanel::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.dragging = None;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn show(&mut self, ctx: &Context, strings: &Strings) -> Vec<PanelAction> {
        let mut out = Vec::new();
        if !self.open {
            return out;
        }
        let t = Tr(strings);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.open = false;
            out.push(PanelAction::Closed);
            return out;
        }
        let screen = ctx.content_rect();
        let size = egui::vec2((screen.width() - 32.0).clamp(320.0, 760.0), (screen.height() - 32.0).clamp(240.0, 520.0));
        let mut close = false;
        let mut cmd = |c: JukeboxCommand| out.push(PanelAction::JukeboxCommand(c));
        egui::Window::new(t.s("Jukebox"))
            .id(Id::unique("omc-jukebox"))
            .collapsible(false)
            .resizable(false)
            .fixed_size(size)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let Some(view) = self.view.clone() else {
                    ui.label(t.s("The jukebox plays the installed game's music: install the game first."));
                    if ui.button(t.s("OK")).clicked() {
                        close = true;
                    }
                    return;
                };
                muted(ui, &t.s("The music of the mounted archives, each piece once. Play plays it piece after piece, in the menus and in races, in place of the game's music. Drag a piece or use Up and Down to set the order; untick one to leave it out."));
                let entry = view.rows.iter().find(|r| Some(&r.id) == view.current.as_ref());
                ui.horizontal(|ui| {
                    if ui.button(t.s("Previous")).on_hover_text(t.s("The piece before")).clicked() {
                        cmd(JukeboxCommand::Previous);
                    }
                    let playing = view.on && !view.paused;
                    let play = ui.add(egui::Button::new(if playing { t.s("Pause") } else { t.s("Play") }).fill(egui::Color32::from_rgb(0xf2, 0xa5, 0x16)));
                    if play.on_hover_text(t.s("Play the list, in place of the game's music")).clicked() {
                        cmd(if playing { JukeboxCommand::Pause } else { JukeboxCommand::Play(None) });
                    }
                    if ui.button(t.s("Next")).on_hover_text(t.s("The next piece")).clicked() {
                        cmd(JukeboxCommand::Next);
                    }
                    let stop = ui.add_enabled(view.on, egui::Button::new(t.s("Stop")));
                    if stop.on_hover_text(t.s("Stop the jukebox: the menus and the tracks play their own music again")).clicked() {
                        cmd(JukeboxCommand::Stop);
                    }
                    let now = if !view.on {
                        t.s("Off: the game plays its own music.")
                    } else {
                        match entry {
                            Some(e) if view.paused => t.a("Paused: <<1>>", &[&e.name]),
                            Some(e) => t.a("Playing: <<1>>", &[&e.name]),
                            None => String::new(),
                        }
                    };
                    ui.label(now);
                    if view.on && entry.is_some() {
                        ui.weak(format!("{} / {}", clock(Some(view.position)), clock(view.duration)));
                    }
                });
                ui.separator();
                let n = view.rows.len();
                let ids: Vec<String> = view.rows.iter().map(|r| r.id.clone()).collect();
                let mut reorder: Option<(usize, usize)> = None;
                let body_h = (ui.available_height() - 40.0).max(80.0);
                egui::ScrollArea::vertical().max_height(body_h).auto_shrink([false, false]).show(ui, |ui| {
                    if n == 0 {
                        muted(ui, &t.s("No music in the mounted archives."));
                        return;
                    }
                    egui::Grid::new("omc-jukebox-list").striped(true).num_columns(6).show(ui, |ui| {
                        for h in ["#", "Play", "Music", "Format", "Played on", ""] {
                            ui.strong(if h.is_empty() || h == "#" { h.to_string() } else { t.s(h) });
                        }
                        ui.end_row();
                        for (i, row) in view.rows.iter().enumerate() {
                            let current = Some(&row.id) == view.current.as_ref();
                            // The number is the row's handle: dragged onto another row it moves the piece there.
                            let handle = ui.add(egui::Label::new((i + 1).to_string()).sense(egui::Sense::drag()));
                            if handle.drag_started() {
                                self.dragging = Some(i);
                            }
                            let mut on = !view.skip.contains(&row.id);
                            if ui.checkbox(&mut on, "").on_hover_text(t.a("Play <<1>>", &[&row.name])).changed() {
                                cmd(JukeboxCommand::SetSkipped(row.id.clone(), !on));
                            }
                            let name = ui.label(if current { egui::RichText::new(&row.name).strong().color(egui::Color32::from_rgb(0xf2, 0xc1, 0x4e)) } else { egui::RichText::new(&row.name) });
                            ui.label(&row.format);
                            ui.label(&row.uses).on_hover_text(&row.uses);
                            ui.horizontal(|ui| {
                                if ui.button(t.s("Play")).on_hover_text(t.s("Play this piece now")).clicked() {
                                    cmd(JukeboxCommand::Play(Some(row.id.clone())));
                                }
                                if ui.add_enabled(i > 0, egui::Button::new(t.s("Up"))).on_hover_text(t.s("Earlier in the list")).clicked() {
                                    reorder = Some((i, i - 1));
                                }
                                if ui.add_enabled(i + 1 < n, egui::Button::new(t.s("Down"))).on_hover_text(t.s("Later in the list")).clicked() {
                                    reorder = Some((i, i + 1));
                                }
                            });
                            ui.end_row();
                            // A drag let go over this row puts the dragged piece here.
                            if let Some(from) = self.dragging {
                                let released = ui.input(|inp| inp.pointer.any_released());
                                let over = ui.input(|inp| inp.pointer.interact_pos()).is_some_and(|p| p.y >= name.rect.top() && p.y <= name.rect.bottom());
                                if released && over {
                                    reorder = Some((from, i));
                                    self.dragging = None;
                                }
                            }
                        }
                    });
                });
                if ui.input(|inp| inp.pointer.any_released()) {
                    self.dragging = None;
                }
                if let Some((from, to)) = reorder.filter(|(a, b)| a != b) {
                    cmd(JukeboxCommand::SetOrder(move_entry(&ids, from, to.min(n.saturating_sub(1)))));
                }
                ui.separator();
                if ui.add(egui::Button::new(t.s("Close")).fill(egui::Color32::from_rgb(0xf2, 0xa5, 0x16))).clicked() {
                    close = true;
                }
            });
        if close {
            self.open = false;
            out.push(PanelAction::Closed);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock() {
        assert_eq!(clock(Some(0.0)), "0:00");
        assert_eq!(clock(Some(125.9)), "2:05");
        assert_eq!(clock(None), "-:--");
        assert_eq!(clock(Some(f64::NAN)), "-:--");
    }

    #[test]
    fn shown_without_an_install() {
        let mut p = JukeboxPanel::new();
        p.open();
        let ctx = egui::Context::default();
        let mut got = Vec::new();
        super::super::test_pass(&ctx, |c| got = p.show(c, &Strings::new(Vec::new())));
        assert!(got.is_empty() && p.is_open());
    }
}
