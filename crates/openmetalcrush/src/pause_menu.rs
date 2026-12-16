//! The race's pause menu, ported from OpenMTM2 `src/ui/screens/race.js` (`pauseMenu`, `setPaused`) in its look
//! (`styles/screens.css` `.race-pause`: the race dimmed under rgba(0, 0, 0, 0.55), the uppercase "Pause" title, a
//! column of 220 px buttons 12 px apart, Resume the primary one; `styles/base.css` `button`). Drawn with egui over the
//! race; the arrows and Enter move through it as the page's focus does, a click picks.
//!
//! In the headset it is the same menu on the pane (`crate::vr_pane`), where OpenMTM2 shows a VR Pause board of its own
//! (`src/game/vr/vr-menus.js`): OMC's own, as the menus' pane is (docs/PARITY.md). There it has Leave VR, which the
//! board has, and no Instant replay: the film is drawn for the window only.

use egui::{Align2, Color32, CornerRadius, Id, RichText, Stroke, Vec2};
use omc_rules::strings::Strings;

/// What a button asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseAction {
    Resume,
    Restart,
    InstantReplay,
    SaveRace,
    Console,
    Options,
    Results,
    LeaveAndWatch,
    /// In the headset: back to the window, the race paused (the VR Pause board's Leave VR).
    LeaveVr,
    EndRace,
}

/// Which buttons the race shows (race.js's `hidden` conditions).
#[derive(Debug, Clone, Copy, Default)]
pub struct PauseButtons {
    /// Restart race: not in a network race.
    pub restart: bool,
    /// Save race (`canSave`).
    pub save: bool,
    /// Console: not in a demo.
    pub console: bool,
    /// Results: a watched race that is over (`watchedOver`).
    pub results: bool,
    /// Leave and watch (`canLeave`, until used).
    pub leave: bool,
    /// A fly-by's menu (`fly-by.js`): Resume, Console, Options, End fly-by.
    pub fly_by: bool,
    /// In the headset: Leave VR, and no Instant replay.
    pub vr: bool,
}

impl PauseButtons {
    fn list(&self) -> Vec<(PauseAction, &'static str)> {
        if self.fly_by {
            let mut v = vec![(PauseAction::Resume, "Resume"), (PauseAction::Console, "Console"), (PauseAction::Options, "Options")];
            if self.vr {
                v.push((PauseAction::LeaveVr, "Leave VR"));
            }
            v.push((PauseAction::EndRace, "End fly-by"));
            return v;
        }
        let mut v = vec![(PauseAction::Resume, "Resume")];
        if self.restart {
            v.push((PauseAction::Restart, "Restart race"));
        }
        if !self.vr {
            v.push((PauseAction::InstantReplay, "Instant replay"));
        }
        if self.save {
            v.push((PauseAction::SaveRace, "Save race"));
        }
        if self.console {
            v.push((PauseAction::Console, "Console"));
        }
        v.push((PauseAction::Options, "Options"));
        if self.results {
            v.push((PauseAction::Results, "Results"));
        }
        if self.leave {
            v.push((PauseAction::LeaveAndWatch, "Leave and watch"));
        }
        if self.vr {
            v.push((PauseAction::LeaveVr, "Leave VR"));
        }
        v.push((PauseAction::EndRace, "End race"));
        v
    }
}

const PANEL: Color32 = Color32::from_rgb(0x17, 0x1c, 0x21);
const PANEL_EDGE: Color32 = Color32::from_rgb(0x2a, 0x32, 0x3a);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe4, 0xd8);
const ACCENT: Color32 = Color32::from_rgb(0xf2, 0xa5, 0x16);
const ACCENT_TEXT: Color32 = Color32::from_rgb(0x1a, 0x12, 0x06);

/// The menu's state while the race is paused: the button the keys are on.
#[derive(Debug, Default)]
pub struct PauseMenu {
    focus: usize,
}

impl PauseMenu {
    /// Opened: the keys start on Resume.
    pub fn reset(&mut self) {
        self.focus = 0;
    }

    /// A key while it is up: the arrows move, Enter picks.
    pub fn key(&mut self, code: &str, buttons: &PauseButtons) -> Option<PauseAction> {
        let list = buttons.list();
        match code {
            "ArrowDown" | "Tab" => self.focus = (self.focus + 1) % list.len(),
            "ArrowUp" => self.focus = (self.focus + list.len() - 1) % list.len(),
            "Enter" | "NumpadEnter" | "Space" => return list.get(self.focus.min(list.len() - 1)).map(|(a, _)| *a),
            _ => {}
        }
        None
    }

    /// Draw it; the button clicked.
    pub fn show(&mut self, ctx: &egui::Context, strings: &Strings, buttons: &PauseButtons) -> Option<PauseAction> {
        let list = buttons.list();
        self.focus = self.focus.min(list.len() - 1);
        let mut picked = None;
        egui::Area::new(Id::unique("omc-pause")).anchor(Align2::CENTER_CENTER, Vec2::ZERO).order(egui::Order::Middle).show(ctx, |ui| {
            // The race dimmed under the menu (`.race-pause`'s rgba(0, 0, 0, 0.55)).
            let screen = egui::Rect::from_center_size(ui.max_rect().center(), Vec2::splat(20000.0));
            ui.set_clip_rect(screen);
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(140));
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(strings.tr("Pause").to_uppercase()).color(Color32::WHITE).size(36.0).strong());
                for (i, (action, tag)) in list.iter().enumerate() {
                    let primary = *action == PauseAction::Resume;
                    let focused = i == self.focus;
                    let text = RichText::new(strings.tr(tag)).size(15.0).color(if primary { ACCENT_TEXT } else { TEXT });
                    let b = egui::Button::new(if primary { text.strong() } else { text })
                        .fill(if primary { ACCENT } else { PANEL })
                        .stroke(Stroke::new(if focused { 2.0 } else { 1.0 }, if focused || primary { ACCENT } else { PANEL_EDGE }))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(220.0, 36.0));
                    let r = ui.add(b);
                    if r.hovered() {
                        self.focus = i;
                    }
                    if r.clicked() {
                        picked = Some(*action);
                    }
                }
            });
        });
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_follow_the_race_and_the_keys_walk_them() {
        let b = PauseButtons { restart: true, save: false, console: true, results: false, leave: false, fly_by: false, vr: false };
        let names: Vec<&str> = b.list().iter().map(|(_, n)| *n).collect();
        assert_eq!(names, ["Resume", "Restart race", "Instant replay", "Console", "Options", "End race"]);
        let mut m = PauseMenu::default();
        assert_eq!(m.key("Enter", &b), Some(PauseAction::Resume));
        m.key("ArrowUp", &b);
        assert_eq!(m.key("Enter", &b), Some(PauseAction::EndRace));
    }

    #[test]
    fn in_the_headset_it_leaves_vr_and_has_no_film() {
        let b = PauseButtons { restart: true, save: false, console: true, results: false, leave: false, fly_by: false, vr: true };
        let names: Vec<&str> = b.list().iter().map(|(_, n)| *n).collect();
        assert_eq!(names, ["Resume", "Restart race", "Console", "Options", "Leave VR", "End race"]);
    }
}
