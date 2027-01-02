//! Driver Check-in, ported from OpenMTM2 `src/ui/screens/drivers.js`: the editable profile name (a name typed picks
//! that driver or makes a new one, `selectOrAddDriver`), the skill level and the truck, with the truck turning in the
//! mini garage (`render/truck-preview.js`, drawn by the app's renderer in the preview's opening).
//!
//! The name box's list of drivers (the page's `<datalist>`) drops under it, a combo box (OMC only, user 2026-12-14),
//! and the truck's name box filters its list as it is typed. The classic skin lays the screen out on the art's places;
//! the modern stage gives the truck's list and its garage the whole right of the screen, with the vehicle's game and
//! its POD under the garage (user 2026-12-14).
//!
//! OMC only (user 2026-12-03): a drag across the preview turns its camera round the truck, the wheel over it zooms
//! (`PreviewControl`, worked by the app's `menu_preview`).

use super::Screen;
use crate::bitmap::context::{MenuContext, PreviewControl, PreviewRequest};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, FontKind, Skin, Ui, SOFT_SHADOW};
use omc_rules::profile::MAX_NAME_LENGTH;

pub const DIFFICULTIES: [&str; 3] = ["Rookie", "Intermediate", "Professional"];

pub struct Drivers {
    name: String,
    message: String,
    /// The Type button beside the truck's box: its list cut to one kind of vehicle (OMC only, user 2026-12-14).
    truck_type: Option<String>,
}

/// A vehicle's kind as the Type button and the preview name it: its game, MTM2 for MTM's own.
pub fn truck_kind(t: &omc_rules::catalog::CatalogTruck) -> String {
    match t.game.as_deref() {
        None | Some("MTM") => "MTM2".to_string(),
        Some(g) => g.to_string(),
    }
}

/// The vehicle's game with, for Monster Truck Madness 2's, the truck format it is written in: "MTM2 (Classic)",
/// "MTM2 (2.1)", "MTM2 (2.2)". A truck in MTM1's format says MTM1 (`truckTypeText`).
pub fn truck_type_text(truck: &omc_rules::catalog::CatalogTruck, t: &dyn Fn(&str) -> String) -> String {
    let kind = truck_kind(truck);
    if kind != "MTM2" {
        return kind;
    }
    match truck.dialect.as_deref() {
        Some("MTM1") => "MTM1".into(),
        Some(d) if d.starts_with("MTM2.") => format!("MTM2 ({})", &d[3..]),
        _ => format!("MTM2 ({})", t("Classic")),
    }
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
        Drivers { name: ctx.data.profiles.current_driver().name.clone(), message: String::new(), truck_type: None }
    }

    fn commit(&mut self, ctx: &mut MenuContext) {
        let before = ctx.data.profiles.current;
        let error = ctx.data.select_player(&self.name);
        self.message = error.unwrap_or_default();
        if self.message.is_empty() {
            ctx.data.dirty.profiles = true;
            if ctx.data.profiles.current != before {
                *ctx.race_config = None;
            }
        }
        if ctx.data.profiles.current_driver().last_truck.is_none() {
            ctx.data.profiles.current_driver_mut().last_truck = ctx.trucks_shown().first().map(|t| t.file.clone());
        }
        self.name = ctx.data.profiles.current_driver().name.clone();
    }
}

/// A POD's path as the preview's foot shows it: the file and its two folders, `../` before them when there are more
/// (`../games/evo2/truck.pod`; user 2026-12-14).
pub fn short_pod_path(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    if parts.len() > 3 {
        format!("../{}", parts[parts.len() - 3..].join("/"))
    } else {
        path.to_string()
    }
}

/// The places of the screen's parts, `[x, y, w, h]` on the stage.
struct Layout {
    name: [f32; 4],
    skill: [f32; 4],
    message: [f32; 4],
    truck: [f32; 4],
    preview: [f32; 4],
    /// The two lines in the preview's bottom corner: the vehicle's type and its POD (modern stage only).
    foot: Option<[f32; 4]>,
    labels: [(&'static str, [f32; 4]); 3],
}

impl Layout {
    /// The classic art's places (DRIVER.BMP's boxes).
    const CLASSIC: Layout = Layout {
        name: [36.0, 160.0, 181.0, 26.0],
        skill: [36.0, 221.0, 181.0, 26.0],
        message: [35.0, 280.0, 184.0, 52.0],
        truck: [355.0, 160.0, 239.0, 25.0],
        preview: [355.0, 201.0, 239.0, 180.0],
        foot: None,
        labels: [("Player Name", [35.0, 134.0, 184.0, 18.0]), ("Skill Level", [35.0, 195.0, 184.0, 18.0]), ("Select Truck", [354.0, 134.0, 242.0, 18.0])],
    };
    /// The modern stage (OMC only, user 2026-12-14): the truck's list and its garage take the whole right of the screen.
    const MODERN: Layout = Layout {
        name: [24.0, 92.0, 196.0, 26.0],
        skill: [24.0, 156.0, 196.0, 26.0],
        message: [24.0, 196.0, 196.0, 52.0],
        truck: [240.0, 92.0, 376.0, 26.0],
        // Down to y 376, the Races screen's weather row's bottom: the same gap over the bar on every screen.
        preview: [240.0, 124.0, 376.0, 252.0],
        foot: Some([244.0, 340.0, 368.0, 32.0]),
        labels: [("Player Name", [24.0, 72.0, 196.0, 18.0]), ("Skill Level", [24.0, 136.0, 196.0, 18.0]), ("Select Truck", [240.0, 72.0, 376.0, 18.0])],
    };
}

impl Screen for Drivers {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let classic = ui.skin == Skin::Classic && ctx.art.ui_image("DRIVER").is_some();
        let l = if classic { &Layout::CLASSIC } else { &Layout::MODERN };
        let out = frame(ui, ctx, &FrameSpec { title: "Driver Check-in", backdrop: Some("DRIVER"), current: Some(BarAction::Drivers), labels: &l.labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        // The name, with the drivers' names in the list under it (OMC: a combo box, user 2026-12-14).
        let names: Vec<String> = ctx.data.profiles.drivers.iter().map(|d| d.name.clone()).collect();
        let ev = ui.combo("drivers.name", l.name, &mut self.name, MAX_NAME_LENGTH, &names, false, true);
        if ev.picked.is_some() || ev.entered {
            self.commit(ctx);
        }
        let skills: Vec<String> = DIFFICULTIES.iter().map(|s| ctx.tr(s)).collect();
        let mut skill = (ctx.data.settings.difficulty as usize).min(2);
        if ui.select("drivers.skill", l.skill, &skills, &mut skill, true) {
            ctx.data.settings.difficulty = skill as u32;
            ctx.data.dirty.settings = true;
        }
        if !self.message.is_empty() {
            ui.paragraph(FontKind::Body, l.message, &ctx.tr(&self.message), colors::ERROR);
        }
        // The truck: typed to filter its list, and the Type button at the box's end to show one kind of vehicle (OMC,
        // user 2026-12-14; the modern stage).
        let shown_trucks: Vec<omc_rules::catalog::CatalogTruck> = ctx.trucks_shown().into_iter().cloned().collect();
        let mut kinds: Vec<String> = Vec::new();
        for t in &shown_trucks {
            let k = truck_kind(t);
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        if self.truck_type.as_ref().is_some_and(|k| !kinds.contains(k)) {
            self.truck_type = None;
        }
        let mut truck_r = l.truck;
        if !classic {
            let caption = ctx.tr("Type");
            let type_w = (ui.text_width(FontKind::Body, &caption) + 26.0).max(52.0);
            truck_r[2] -= type_w;
            let mut options = vec![ctx.tr("All")];
            options.extend(kinds.iter().cloned());
            let mut ti = self.truck_type.as_ref().and_then(|k| kinds.iter().position(|x| x == k)).map_or(0, |i| i + 1);
            let type_r = [truck_r[0] + truck_r[2], truck_r[1], type_w, truck_r[3]];
            if ui.select_captioned("drivers.truckType", type_r, &options, &mut ti, !shown_trucks.is_empty(), Some((&caption, self.truck_type.is_some()))) {
                self.truck_type = (ti > 0).then(|| kinds[ti - 1].clone());
            }
        }
        let trucks: Vec<(String, String)> = shown_trucks.iter().map(|t| (t.file.clone(), t.name.clone())).collect();
        let listed: Vec<usize> = (0..shown_trucks.len()).filter(|&i| self.truck_type.as_ref().is_none_or(|k| &truck_kind(&shown_trucks[i]) == k)).collect();
        let labels: Vec<String> = listed.iter().map(|&i| trucks[i].1.clone()).collect();
        let current = ctx.player_truck();
        let at = trucks.iter().position(|t| Some(&t.0) == current.as_ref()).unwrap_or(0);
        let mut shown = trucks.get(at).map(|t| t.1.clone()).unwrap_or_default();
        if let Some(k) = ui.combo("drivers.truck", truck_r, &mut shown, 40, &labels, true, !labels.is_empty()).picked {
            ctx.data.profiles.current_driver_mut().last_truck = Some(trucks[listed[k]].0.clone());
            ctx.data.dirty.profiles = true;
        }
        let current = ctx.player_truck();
        let at = trucks.iter().position(|t| Some(&t.0) == current.as_ref()).unwrap_or(0);
        if let Some((file, _)) = trucks.get(at) {
            let rect = l.preview;
            let drag = ui.drag_area("drivers.preview", rect);
            let control = PreviewControl { drag: drag.map_or(0.0, |d| d[0]), held: drag.is_some(), zoom: ui.wheel_over(rect) };
            ctx.preview = Some(PreviewRequest { truck: file.clone(), rect, mode: "turn", control });
            // In the garage's bottom corner: the vehicle's game and its POD, on a dark plate as the Races screen's place
            // name is.
            if let (Some(foot), Some(truck)) = (l.foot, ctx.catalog.truck(file)) {
                let lines = [format!("{}: {}", ctx.tr("Type"), truck_type_text(truck, &|s| ctx.tr(s))), format!("{}: {}", ctx.tr("Pod"), short_pod_path(&truck.pod))];
                let font = FontKind::Px(12);
                let w = lines.iter().map(|t| ui.text_width(font, t)).fold(0.0f32, f32::max).min(foot[2] - 20.0) + 20.0;
                let plate = [foot[0], foot[1], w, foot[3]];
                ui.round_box(plate, 3.0, 0.0, [0, 0, 0, 150], [0, 0, 0, 150], [0; 4], None);
                let h = foot[3] / 2.0;
                for (i, line) in lines.iter().enumerate() {
                    ui.text_in_shadowed(font, [plate[0] + 6.0, plate[1] + i as f32 * h, plate[2] - 10.0, h], line, colors::WHITE, Align::Left, SOFT_SHADOW);
                }
            }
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

    #[test]
    fn the_type_says_which_format_an_mtm2_truck_is_in() {
        let of = |dialect: &str, game: Option<&str>| {
            truck_type_text(&omc_rules::catalog::CatalogTruck { dialect: Some(dialect.into()), game: game.map(String::from), ..Default::default() }, &|s| s.to_string())
        };
        assert_eq!(of("MTM2", None), "MTM2 (Classic)");
        assert_eq!(of("MTM2.1", Some("MTM")), "MTM2 (2.1)");
        assert_eq!(of("MTM2.2", None), "MTM2 (2.2)");
        assert_eq!(of("MTM1", None), "MTM1");
        assert_eq!(of("EVO2", Some("EVO2")), "EVO2");
    }

    #[test]
    fn a_pod_path_keeps_its_last_two_folders() {
        assert_eq!(short_pod_path("TRUCK2.POD"), "TRUCK2.POD");
        assert_eq!(short_pod_path("/Users/me/games/evo2/truck.pod"), "../games/evo2/truck.pod");
        assert_eq!(short_pod_path("C:\\Games\\MTM2\\Addons\\BIGFOOT.POD"), "../MTM2/Addons/BIGFOOT.POD");
        assert_eq!(short_pod_path("evo2/truck.pod"), "evo2/truck.pod");
    }
}
