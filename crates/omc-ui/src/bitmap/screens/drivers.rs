//! Driver Check-in, ported from OpenMTM2 `src/ui/screens/drivers.js`: the editable profile name (a name typed picks
//! that driver or makes a new one, `selectOrAddDriver`), the skill level and the truck, with the truck turning in the
//! mini garage (`render/truck-preview.js`, drawn by the app's renderer in the preview's opening).
//!
//! The name box's list of drivers (the page's `<datalist>`) is the small drop-down beside it. Both skins lay the screen
//! out on the art's places (`frame` always answers `classic`), so the modern stage has no Races button of its own: the
//! bar's Races leads on.
//!
//! OMC only (user 2026-12-03): a drag across the preview turns its camera round the truck, the wheel over it zooms
//! (`PreviewControl`, worked by the app's `menu_preview`).

use super::Screen;
use crate::bitmap::context::{MenuContext, PreviewControl, PreviewRequest};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, FontKind, Ui, SOFT_SHADOW};
use omc_rules::profile::MAX_NAME_LENGTH;

pub const DIFFICULTIES: [&str; 3] = ["Rookie", "Intermediate", "Professional"];

pub struct Drivers {
    name: String,
    message: String,
}

impl Drivers {
    pub fn new(ctx: &mut MenuContext) -> Drivers {
        // A driver with no truck takes the first one shown.
        if ctx.data.profiles.current_driver().last_truck.is_none() {
            if let Some(t) = ctx.trucks_shown().first().map(|t| t.file.clone()) {
                ctx.data.profiles.current_driver_mut().last_truck = Some(t);
                ctx.data.dirty.profiles = true;
            }
        }
        Drivers { name: ctx.data.profiles.current_driver().name.clone(), message: String::new() }
    }

    fn commit(&mut self, ctx: &mut MenuContext) {
        let error = ctx.data.profiles.select_or_add_driver(&self.name);
        self.message = error.unwrap_or_default();
        if self.message.is_empty() {
            ctx.data.dirty.profiles = true;
        }
        if ctx.data.profiles.current_driver().last_truck.is_none() {
            ctx.data.profiles.current_driver_mut().last_truck = ctx.trucks_shown().first().map(|t| t.file.clone());
        }
        self.name = ctx.data.profiles.current_driver().name.clone();
    }
}

impl Screen for Drivers {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let labels = [("Player Name", [35.0, 134.0, 184.0, 18.0]), ("Skill Level", [35.0, 195.0, 184.0, 18.0]), ("Select Truck", [354.0, 134.0, 242.0, 18.0])];
        let out = frame(ui, ctx, &FrameSpec { title: "Driver Check-in", backdrop: Some("DRIVER"), current: Some(BarAction::Drivers), labels: &labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        if ui.text_field("drivers.name", [35.0, 156.0, 154.0, 26.0], &mut self.name, MAX_NAME_LENGTH) {
            self.commit(ctx);
        }
        let names: Vec<String> = ctx.data.profiles.drivers.iter().map(|d| d.name.clone()).collect();
        let mut pick = ctx.data.profiles.current;
        if ui.select("drivers.list", [191.0, 156.0, 28.0, 26.0], &names, &mut pick, true) {
            self.name = names[pick].clone();
            self.commit(ctx);
        }
        let skills: Vec<String> = DIFFICULTIES.iter().map(|s| ctx.tr(s)).collect();
        let mut skill = (ctx.data.settings.difficulty as usize).min(2);
        if ui.select("drivers.skill", [35.0, 217.0, 184.0, 26.0], &skills, &mut skill, true) {
            ctx.data.settings.difficulty = skill as u32;
            ctx.data.dirty.settings = true;
        }
        if !self.message.is_empty() {
            ui.paragraph(FontKind::Body, [35.0, 280.0, 184.0, 52.0], &ctx.tr(&self.message), colors::ERROR);
        }
        let trucks: Vec<(String, String)> = ctx.trucks_shown().iter().map(|t| (t.file.clone(), t.name.clone())).collect();
        let labels: Vec<String> = trucks.iter().map(|t| t.1.clone()).collect();
        let current = ctx.data.profiles.current_driver().last_truck.clone();
        let mut at = trucks.iter().position(|t| Some(&t.0) == current.as_ref()).unwrap_or(0);
        if ui.select("drivers.truck", [354.0, 156.0, 242.0, 26.0], &labels, &mut at, !trucks.is_empty()) {
            ctx.data.profiles.current_driver_mut().last_truck = Some(trucks[at].0.clone());
            ctx.data.dirty.profiles = true;
        }
        if let Some((file, _)) = trucks.get(at) {
            if let Some(truck) = ctx.catalog.truck(file) {
                let pod = format!("POD: {}", truck.pod.replace('/', "\\"));
                ui.text_in_shadowed(FontKind::Px(10), [230.0, 182.0, 366.0, 16.0], &pod, colors::WHITE, Align::Right, SOFT_SHADOW);
            }
            let rect = [354.0, 199.0, 242.0, 184.0];
            let drag = ui.drag_area("drivers.preview", rect);
            let control = PreviewControl { drag: drag.map_or(0.0, |d| d[0]), held: drag.is_some(), zoom: ui.wheel_over(rect) };
            ctx.preview = Some(PreviewRequest { truck: file.clone(), rect, mode: "turn", control });
        }
        Nav::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::NetView;

    #[test]
    fn the_screen_is_written_in_the_language_in_force() {
        let mut h = Harness::new();
        h.strings = omc_rules::strings::load_strings("es", Vec::new());
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, Drivers::new);
        h.frame(&mut screen, &net, None, "", Vec::new());
        // The title and the art's labels the modern stage writes: "Driver Check-in", "Player Name", "Skill Level".
        for want in ["REGISTRO DE CONDUCTOR", "NOMBRE DEL JUGADOR", "HABILIDAD"] {
            assert!(h.texts.iter().any(|t| t == want), "{want}: {:?}", h.texts);
        }
    }
}
