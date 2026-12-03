//! The Garage, ported from OpenMTM2 `src/ui/screens/garage.js`: the tire cut and suspension as rings on the art's
//! pictures, the transfer gear as a slider (MONSTER_EXE_ANALYSIS.md 8.5). A 4x4 Evolution vehicle also has the Evo
//! garage's tread and five sliders (EVO2_PHYSICS.md 2.2). Truck selection lives on Driver Check-in.
//!
//! A CART Precision Racing car lists the setup CPR's garage holds (`cprPanel`, omc-rules `cpr_garage`), with the game's
//! own `.gar` files to load and save through the desktop's file dialogs.

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui, SOFT_SHADOW};
use omc_rules::menu_data::{evo_slider_reading, garage_summary, EVO_GARAGE_SLIDERS, EVO_TREADS};
use omc_rules::profile::{Garage as Setup, DEFAULT_EVO_GARAGE};

const TIRE_CUT_DOTS: [[f32; 2]; 3] = [[459.0, 45.0], [428.0, 96.0], [408.0, 160.0]];
const STUDDED_DOT: [f32; 2] = [500.0, 160.0];
const SUSPENSION_DOTS: [[f32; 2]; 3] = [[447.0, 277.0], [490.0, 320.0], [546.0, 345.0]];
const SLIDER_RECT: [f32; 4] = [44.0, 346.0, 280.0, 22.0];
const EXTRA_RECT: [f32; 4] = [20.0, 58.0, 372.0, 258.0];
/// The slider's two ends add up to this: it runs the other way from the setting.
const TRANSFER_ENDS: f64 = 600.0 + 2000.0;
const TIRE_CUTS: [&str; 3] = ["Shallow", "Medium", "Deep"];
const SUSPENSIONS: [&str; 3] = ["Soft", "Medium", "Hard"];

/// The game a vehicle comes from, by its `<GAME>:<file>` name.
fn vehicle_game(file: Option<&str>) -> Option<String> {
    let (g, _) = file?.split_once(':')?;
    let g = g.to_uppercase();
    matches!(g.as_str(), "EVO1" | "EVO2" | "CPR").then_some(g)
}

pub struct Garage {
    game: Option<String>,
}

impl Garage {
    pub fn new(ctx: &mut MenuContext) -> Garage {
        // The truck the race would take (`player_truck`: the driver's, or the first shown when its archive is gone),
        // not the stored `last_truck`, which still names a removed truck (OpenMTM2 reads `lastTruck`: OPENMTM2_BUGS.md).
        Garage { game: vehicle_game(ctx.player_truck().as_deref()) }
    }
}

fn evo_value(s: &Setup, key: &str) -> Option<f64> {
    let e = &s.evo;
    match key {
        "springs" => e.springs,
        "axleRatio" => Some(e.axle_ratio),
        "brakeBalance" => Some(e.brake_balance),
        "torqueSplit" => e.torque_split,
        _ => Some(e.handling),
    }
}

fn set_evo(s: &mut Setup, key: &str, v: Option<f64>) {
    let e = &mut s.evo;
    match key {
        "springs" => e.springs = v,
        "axleRatio" => e.axle_ratio = v.unwrap_or(0.5),
        "brakeBalance" => e.brake_balance = v.unwrap_or(0.5),
        "torqueSplit" => e.torque_split = v,
        _ => e.handling = v.unwrap_or(0.5),
    }
}

impl Screen for Garage {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let evo = matches!(self.game.as_deref(), Some("EVO1" | "EVO2"));
        let cuts: Vec<[f32; 2]> = if evo { [&TIRE_CUT_DOTS[..], &[STUDDED_DOT]].concat() } else { TIRE_CUT_DOTS.to_vec() };
        let cut_names: &[&str] = if evo { &EVO_TREADS } else { &TIRE_CUTS };
        let mut labels: Vec<(&str, [f32; 4])> = vec![("Tire Cut", [330.0, 18.0, 120.0, 18.0])];
        labels.extend(cuts.iter().zip(cut_names).map(|(c, n)| (*n, [c[0] + 16.0, c[1] - 9.0, 80.0, 18.0])));
        labels.push(("Suspension", [400.0, 230.0, 120.0, 18.0]));
        labels.extend(SUSPENSION_DOTS.iter().zip(SUSPENSIONS).map(|(c, n)| (n, [c[0] + 16.0, c[1] - 9.0, 80.0, 18.0])));
        labels.push(("Transfer Gear", [44.0, 326.0, 280.0, 16.0]));
        let out = frame(ui, ctx, &FrameSpec { title: "Garage", backdrop: Some("GARAGE"), current: Some(BarAction::Garage), labels: &labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut setup = ctx.data.profiles.current_driver().garage.clone();
        let before = setup.clone();
        // The rings: the art's own circles, lit when chosen.
        let ring = |ui: &mut Ui, key: &str, c: [f32; 2], on: bool| -> bool {
            let r = [c[0] - 13.0, c[1] - 13.0, 26.0, 26.0];
            if on {
                ui.frame_rect([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], colors::GOLD);
                ui.frame_rect(r, colors::GOLD);
                ui.frame_rect([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], [0xf2, 0xc1, 0x4e, 140]);
            }
            if !ui.skin_is_classic() {
                ui.frame_rect([r[0] + 6.0, r[1] + 6.0, 14.0, 14.0], [0x6c, 0x7f, 0xb3, 255]);
                if on {
                    ui.fill([r[0] + 7.0, r[1] + 7.0, 12.0, 12.0], colors::GOLD);
                }
            }
            ui.button(key, r, "", ButtonStyle::Hotspot, true)
        };
        for (i, c) in cuts.iter().enumerate() {
            let on = if evo { setup.evo.tread as usize == i } else { setup.tire_cut as usize == i };
            if ring(ui, &format!("garage.cut.{i}"), *c, on) {
                if evo {
                    setup.evo.tread = i as u8;
                    if i <= 2 {
                        setup.tire_cut = i as u8;
                    }
                } else {
                    setup.tire_cut = i as u8;
                }
            }
        }
        for (i, c) in SUSPENSION_DOTS.iter().enumerate() {
            if ring(ui, &format!("garage.susp.{i}"), *c, setup.suspension as usize == i) {
                setup.suspension = i as u8;
            }
        }
        let mut slider = TRANSFER_ENDS - setup.transfer_setting as f64;
        if ui.slider("garage.transfer", SLIDER_RECT, 600.0, 2000.0, 100.0, &mut slider, true) {
            let next = (TRANSFER_ENDS - slider) as i32;
            ctx.sounds.push((if next < setup.transfer_setting { "SLIDERUP" } else { "SLIDERDN" }, 0.65));
            setup.transfer_setting = next;
        }
        // The reading beside the slider (`regions.summary`). On the art it keeps clear of the painted "SUSPENSION", which
        // starts at x 398: the game's font is wider than the page's, so it is centred in the free part and steps down to
        // the small font when the body font does not fit there.
        let summary = garage_summary(&setup).to_lowercase();
        if out.art {
            let free = [328.0, 342.0, 68.0, 30.0];
            // `.garage-summary`: bold white, lower case, centred, the soft shadow.
            let font = if ui.text_width(FontKind::Bold, &summary) <= free[2] { FontKind::Bold } else { FontKind::PxBold(11) };
            ui.text_in_shadowed(font, free, &summary, colors::WHITE, Align::Centre, SOFT_SHADOW);
        } else {
            ui.text_in_shadowed(FontKind::Bold, [328.0, 342.0, 104.0, 30.0], &summary, colors::WHITE, Align::Centre, SOFT_SHADOW);
        }
        match self.game.as_deref() {
            Some("EVO1" | "EVO2") => evo_panel(ui, ctx, &mut setup),
            Some("CPR") => cpr_panel(ui, ctx, &mut setup),
            _ => {}
        }
        if setup != before {
            ctx.data.profiles.current_driver_mut().garage = setup;
            ctx.data.dirty.profiles = true;
        }
        Nav::Stay
    }
}

/// `evoPanel`: the 4x4 Evolution garage, the tire type and the game's five sliders with their readings.
fn evo_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    let r = EXTRA_RECT;
    ui.panel(r);
    let (x0, mut y) = (r[0] + 10.0, r[1] + 6.0);
    ui.text(FontKind::Bold, x0, y, &ctx.tr("4x4 Evolution settings"), colors::GOLD);
    y += 18.0;
    ui.text(FontKind::Body, x0, y + 3.0, &ctx.tr("Tire Type"), colors::WHITE);
    for (i, t) in EVO_TREADS.iter().enumerate() {
        let b = [r[0] + 120.0 + i as f32 * 62.0, y, 58.0, 18.0];
        let style = if setup.evo.tread as usize == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("garage.tread.{i}"), b, &ctx.tr(t), style, true) {
            setup.evo.tread = i as u8;
            if i <= 2 {
                setup.tire_cut = i as u8;
            }
        }
    }
    y += 24.0;
    for s in &EVO_GARAGE_SLIDERS {
        let v = evo_value(setup, s.key);
        ui.text(FontKind::Body, x0, y, &ctx.tr(s.label), colors::WHITE);
        ui.text(FontKind::Body, x0 + 120.0, y, &ctx.tr(&evo_slider_reading(s.key, v)), colors::GOLD);
        if s.stock && ui.button(&format!("garage.stock.{}", s.key), [r[0] + r[2] - 60.0, y - 2.0, 50.0, 16.0], &ctx.tr("Stock"), ButtonStyle::Normal, true) {
            set_evo(setup, s.key, None);
        }
        y += 16.0;
        ui.text_in(FontKind::Small, [x0, y, 70.0, 16.0], &ctx.tr(s.ends[0]), colors::MUTED, Align::Centre);
        ui.text_in(FontKind::Small, [r[0] + r[2] - 80.0, y, 70.0, 16.0], &ctx.tr(s.ends[1]), colors::MUTED, Align::Centre);
        let mut pct = (v.unwrap_or(0.5) * 100.0).round();
        if ui.slider(&format!("garage.evo.{}", s.key), [x0 + 74.0, y, r[2] - 168.0, 16.0], 0.0, 100.0, 5.0, &mut pct, true) {
            let before = v.unwrap_or(0.5);
            let next = pct / 100.0;
            ctx.sounds.push((if next < before { "SLIDERDN" } else { "SLIDERUP" }, 0.65));
            set_evo(setup, s.key, Some(next));
        }
        y += 20.0;
    }
    if ui.button("garage.evo.default", [x0, r[1] + r[3] - 26.0, 120.0, 20.0], &ctx.tr("Default Settings"), ButtonStyle::Normal, true) {
        setup.evo = DEFAULT_EVO_GARAGE;
        setup.tire_cut = setup.evo.tread.min(2);
    }
    let physics = serde_json::to_value(ctx.data.settings.physics).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    if !matches!(physics.as_str(), "auto" | "evo1" | "evo2") {
        ui.paragraph(FontKind::Small, [x0 + 128.0, r[1] + r[3] - 28.0, r[2] - 148.0, 28.0], &ctx.tr("Used when the race runs on a 4x4 Evolution physics model (Options, Physics)."), colors::MUTED);
    }
}

/// `cprPanel`: a CART Precision Racing car's setup, the parts the CPR model uses, as sliders and choices, and the
/// game's `.gar` files to load and save. Untouched, the car runs the stock setup; the first change makes it the
/// player's. Two columns, to hold in the art's free part what the page scrolls.
fn cpr_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    use omc_rules::cpr_garage::*;
    // A `.gar` the player opened.
    if let Some(f) = ctx.take_file("cpr-gar") {
        if let Some(loaded) = cpr_setup_from_gar(&f.bytes) {
            setup.cpr = Some(cpr_setup_value(&loaded));
        }
    }
    let r = EXTRA_RECT;
    ui.panel(r);
    ui.text(FontKind::Bold, r[0] + 8.0, r[1] + 4.0, &ctx.tr("CART Precision Racing setup"), colors::GOLD);
    let mut current = clean_cpr_setup(setup.cpr.as_ref()).unwrap_or_else(stock_cpr_setup);
    let before = current.clone();
    let lh = 14.0;
    let col_w = (r[2] - 24.0) / 2.0;
    let mut y = [r[1] + 22.0, r[1] + 22.0];
    let mut group = "";
    for s in &CPR_GARAGE_SLIDERS {
        let c = if s.group == "Car" { 1 } else { 0 };
        let x = r[0] + 8.0 + c as f32 * (col_w + 8.0);
        if s.group != group {
            group = s.group;
            ui.text(FontKind::Small, x, y[c], &ctx.tr(group).to_uppercase(), colors::MUTED);
            y[c] += lh - 2.0;
        }
        let v = (s.get)(&current);
        ui.text_in(FontKind::Small, [x, y[c], 74.0, lh], &ctx.tr(s.label), colors::WHITE, Align::Left);
        let mut val = v;
        if ui.slider(&format!("garage.cpr.{}", s.id), [x + 76.0, y[c] + 1.0, col_w - 76.0 - 50.0, lh - 2.0], s.min, s.max, s.step, &mut val, true) {
            (s.set)(&mut current, val);
        }
        ui.text_in(FontKind::Small, [x + col_w - 48.0, y[c], 48.0, lh], &(s.show)((s.get)(&current)), colors::GOLD, Align::Right);
        y[c] += lh;
    }
    // The differential and the tires, under the car's sliders.
    let x = r[0] + 16.0 + col_w;
    let mut yy = y[1] + 4.0;
    let strings = ctx.strings;
    let choice = |ui: &mut Ui, key: &str, label: &str, options: &[(f64, &str)], value: f64, yy: f32| -> Option<f64> {
        ui.text_in(FontKind::Small, [x, yy, 74.0, 20.0], &strings.tr(label), colors::WHITE, Align::Left);
        let labels: Vec<String> = options.iter().map(|o| strings.tr(o.1)).collect();
        let mut i = options.iter().position(|o| o.0 == value).unwrap_or(0);
        ui.select(key, [x + 76.0, yy, col_w - 76.0, 20.0], &labels, &mut i, true).then(|| options[i].0)
    };
    if let Some(d) = choice(ui, "garage.cpr.diff", "Differential", &CPR_DIFFERENTIALS, current.differential_type, yy) {
        current.differential_type = d;
    }
    yy += 24.0;
    if let Some(c) = choice(ui, "garage.cpr.tires", "Tires", &CPR_COMPOUNDS, current.tire_compound[0], yy) {
        current.tire_compound = [c; 4];
    }
    if current != before {
        setup.cpr = Some(cpr_setup_value(&current));
    }
    // The game's setups: a `.gar` in, or the car's setup out as one; Default Settings is the stock setup again.
    let by = r[1] + r[3] - 24.0;
    let mut bx = r[0] + 8.0;
    for (key, tag) in [("load", "Load Settings"), ("save", "Save Settings"), ("default", "Default Settings")] {
        let label = ctx.tr(tag);
        let w = ui.text_width(FontKind::Small, &label) + 16.0;
        if ui.button(&format!("garage.cpr.{key}"), [bx, by, w, 20.0], &label, ButtonStyle::Normal, true) {
            match key {
                "load" => ctx.actions.push(crate::bitmap::context::MenuAction::OpenFile { purpose: "cpr-gar", title: "Load Settings", extensions: &["gar", "GAR", "txt"] }),
                "save" => ctx.actions.push(crate::bitmap::context::MenuAction::SaveFile { title: "Save Settings", name: "openmtm2.gar".into(), bytes: cpr_setup_to_gar(Some(&current)).into_bytes(), extensions: &["gar"] }),
                _ => setup.cpr = None,
            }
        }
        bx += w + 6.0;
    }
    let physics = serde_json::to_value(ctx.data.settings.physics).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    if !matches!(physics.as_str(), "auto" | "track" | "cpr") {
        ui.paragraph(FontKind::Small, [bx + 4.0, by - 4.0, r[0] + r[2] - bx - 10.0, 28.0], &ctx.tr("Used when the race runs on the CART Precision Racing physics model (Options, Physics)."), colors::MUTED);
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::NetView;
    use omc_rules::catalog::CatalogTruck;

    fn truck(file: &str, game: Option<&str>) -> CatalogTruck {
        CatalogTruck { file: file.into(), name: file.into(), game: game.map(String::from), ..Default::default() }
    }

    #[test]
    fn a_removed_trucks_garage_follows_the_truck_the_race_takes() {
        let mut h = Harness::new();
        h.catalog.trucks = vec![truck("BIGFOOT.TRK", None), truck("EVO2:HUMMER.TRK", Some("EVO2"))];
        h.data.profiles.current_driver_mut().last_truck = Some("EVO2:HUMMER.TRK".into());
        let net = NetView::default();
        let (game, _) = h.with(&net, |ctx| Garage::new(ctx).game);
        assert_eq!(game.as_deref(), Some("EVO2"));
        // The Evo 2 archive is gone: the race falls back to the first truck shown, and so does the Garage.
        h.catalog.trucks.truncate(1);
        let (game, _) = h.with(&net, |ctx| Garage::new(ctx).game);
        assert_eq!(game, None);
    }
}
