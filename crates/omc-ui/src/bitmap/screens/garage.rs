//! The Garage, ported from OpenMTM2 `src/ui/screens/garage.js`: the tire cut and suspension as rings on the art's
//! pictures, the transfer gear as a slider (MONSTER_EXE_ANALYSIS.md 8.5). A 4x4 Evolution vehicle also has the Evo
//! garage's tread and five sliders (EVO2_PHYSICS.md 2.2). Truck selection lives on Driver Check-in.
//!
//! A CART Precision Racing car lists the setup CPR's garage holds (`cprPanel`, omc-rules `cpr_garage`), with the game's
//! own `.gar` files to load and save through the desktop's file dialogs.

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::draw::Image;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, stage_label, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Skin, Ui, SOFT_SHADOW};
use omc_rules::menu_data::{evo_slider_reading, garage_summary, EVO_GARAGE_SLIDERS, EVO_TREADS};
use omc_rules::profile::{Garage as Setup, DEFAULT_EVO_GARAGE};

const TIRE_CUT_DOTS: [[f32; 2]; 3] = [[459.0, 46.0], [428.0, 94.0], [409.0, 161.0]];
// Right edges of the painted words in GARAGE.BMP. Studded has no painted label.
const CUT_ENDS: [f32; 3] = [551.0, 503.0, 478.0];
const SUSPENSION_ENDS: [f32; 3] = [514.0, 577.0, 613.0];
const STUDDED_DOT: [f32; 2] = [500.0, 160.0];
const SUSPENSION_DOTS: [[f32; 2]; 3] = [[447.0, 278.0], [492.0, 320.0], [546.0, 345.0]];
const SLIDER_RECT: [f32; 4] = [62.0, 347.0, 245.0, 21.0];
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
    /// The vehicle's game as Driver Check-in names it ("MTM2", "MTM1", "EVO2", "CPR"...), for the modern header.
    kind: String,
}

impl Garage {
    pub fn new(ctx: &mut MenuContext) -> Garage {
        // The truck the race would take (`player_truck`: the driver's, or the first shown when its archive is gone),
        // not the stored `last_truck`, which still names a removed truck (OpenMTM2 reads `lastTruck`: OPENMTM2_BUGS.md).
        let file = ctx.player_truck();
        let game = vehicle_game(file.as_deref());
        let kind = file.as_deref().and_then(|f| ctx.catalog.truck(f)).map(super::drivers::truck_kind).or_else(|| game.clone()).unwrap_or_else(|| "MTM2".into());
        Garage { game, kind }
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

/// `n` points on the left half of a circle about `centre` (a "(" from top to bottom), from `from` to `to` degrees
/// (0 to the right, counter-clockwise, y down on the stage).
fn arc(n: usize, centre: [f32; 2], radius: f32, from: f32, to: f32) -> Vec<[f32; 2]> {
    (0..n)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / (n.max(2) - 1) as f32).to_radians();
            [(centre[0] + radius * a.cos()).round(), (centre[1] - radius * a.sin()).round()]
        })
        .collect()
}

/// The modern stage's Garage (OMC only, user 2026-12-14): one box headed with the vehicle's game, each setting in a
/// box of its own inside it, the transfer gear's along the bottom for every game.
const MAIN_BOX: [f32; 4] = [20.0, 58.0, 600.0, 318.0];
const LEFT_BOX: [f32; 4] = [32.0, 90.0, 282.0, 228.0];
const RIGHT_BOX: [f32; 4] = [326.0, 90.0, 282.0, 228.0];
const TRANSFER_BOX: [f32; 4] = [32.0, 326.0, 576.0, 42.0];
/// An MTM truck's rings on a half circle in their box: the centre's offset from the box's left and top, the radius.
const RING_ARC: ([f32; 2], f32) = ([160.0, 126.0], 70.0);

/// A ring: the art's own circle, lit when chosen; the modern stage draws a tick box in it.
fn ring(ui: &mut Ui, key: &str, c: [f32; 2], end: f32, on: bool, radio: Option<&Image>) -> bool {
    if ui.skin_is_classic() {
        let r = [c[0] - 12.0, c[1] - 12.0, 25.0, 25.0];
        return ui.button_art_hit(key, r, [r[0], r[1], end - r[0], r[3]], "", ButtonStyle::ToggleArt { selected: on }, true, "RADIOOFF", radio);
    }
    let r = [c[0] - 13.0, c[1] - 13.0, 26.0, 26.0];
    if on {
        ui.frame_rect([r[0] - 1.0, r[1] - 1.0, r[2] + 2.0, r[3] + 2.0], colors::GOLD);
        ui.frame_rect(r, colors::GOLD);
        ui.frame_rect([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], [0xf2, 0xc1, 0x4e, 140]);
    }
    ui.frame_rect([r[0] + 6.0, r[1] + 6.0, 14.0, 14.0], [0x6c, 0x7f, 0xb3, 255]);
    if on {
        ui.fill([r[0] + 7.0, r[1] + 7.0, 12.0, 12.0], colors::GOLD);
    }
    ui.button_art_hit(key, r, [r[0], r[1], end - r[0], r[3]], "", ButtonStyle::Hotspot, true, "RADIOOFF", None)
}

/// The transfer gear's slider, with its sounds.
fn transfer_slider(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    let mut slider = TRANSFER_ENDS - setup.transfer_setting as f64;
    let before = slider;
    if ui.skin_is_classic() {
        for (name, x, delta) in [("LEFT", r[0] - 21.0, -100.0), ("RIGHT", r[0] + r[2], 100.0)] {
            let img = ctx.art.ui_image(name);
            if ui.button_art(name, [x, r[1], 21.0, 21.0], "", ButtonStyle::Hotspot, true, "none", img.as_ref()) {
                slider = (slider + delta).clamp(600.0, 2000.0);
            }
        }
    }
    ui.slider("garage.transfer", r, 600.0, 2000.0, 100.0, &mut slider, true);
    if slider != before {
        let next = (TRANSFER_ENDS - slider) as i32;
        ctx.sounds.push((if next < setup.transfer_setting { "SLIDERUP" } else { "SLIDERDN" }, 0.65));
        setup.transfer_setting = next;
    }
}

/// The physics a setup is used under, as the Options' Physics names it.
fn physics_id(ctx: &MenuContext) -> String {
    serde_json::to_value(ctx.data.settings.physics).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

impl Screen for Garage {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let classic = ui.skin == Skin::Classic && ctx.art.ui_image("GARAGE").is_some();
        if !classic {
            return self.modern(ui, ctx);
        }
        let evo = matches!(self.game.as_deref(), Some("EVO1" | "EVO2"));
        let cut_names: &[&str] = if evo { &EVO_TREADS } else { &TIRE_CUTS };
        let cuts = if evo { [&TIRE_CUT_DOTS[..], &[STUDDED_DOT]].concat() } else { TIRE_CUT_DOTS.to_vec() };
        // The art's name boxes are 80 px, the names centred in them.
        let name_box = |c: &[f32; 2]| -> [f32; 4] { [c[0] + 16.0, c[1] - 9.0, 80.0, 18.0] };
        let mut labels: Vec<(&str, [f32; 4])> = vec![("Tire Cut", [330.0, 18.0, 120.0, 18.0])];
        labels.extend(cuts.iter().zip(cut_names).map(|(c, n)| (*n, name_box(c))));
        labels.push(("Suspension", [400.0, 230.0, 120.0, 18.0]));
        labels.extend(SUSPENSION_DOTS.iter().zip(SUSPENSIONS).map(|(c, n)| (n, name_box(c))));
        labels.push(("Transfer Gear", [44.0, 326.0, 280.0, 16.0]));
        let out = frame(ui, ctx, &FrameSpec { title: "Garage", backdrop: Some("GARAGE"), current: Some(BarAction::Garage), labels: &labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut setup = ctx.data.profiles.current_driver().garage.clone();
        let before = setup.clone();
        let radio = ctx.art.ui_image("RADIOBTN");
        self.cut_rings(ui, &mut setup, &cuts, &CUT_ENDS, radio.as_ref());
        for (i, c) in SUSPENSION_DOTS.iter().enumerate() {
            if ring(ui, &format!("garage.susp.{i}"), *c, SUSPENSION_ENDS[i], setup.suspension as usize == i, radio.as_ref()) {
                setup.suspension = i as u8;
            }
        }
        transfer_slider(ui, ctx, &mut setup, SLIDER_RECT);
        ui.text_in(FontKind::Px(12), [334.0, 347.0, 34.0, 21.0], &setup.transfer_setting.to_string(), [0, 255, 0, 255], Align::Left);
        // The settings box: the art's free part.
        match self.game.as_deref() {
            Some("EVO1" | "EVO2") => evo_panel(ui, ctx, &mut setup, EXTRA_RECT),
            Some("CPR") => cpr_panel(ui, ctx, &mut setup, EXTRA_RECT),
            _ => {}
        }
        self.keep(ctx, setup, &before);
        Nav::Stay
    }
}

impl Garage {
    /// The tire cut's rings (an Evolution vehicle's four treads on the art).
    fn cut_rings(&self, ui: &mut Ui, setup: &mut Setup, cuts: &[[f32; 2]], ends: &[f32], radio: Option<&Image>) {
        let evo = matches!(self.game.as_deref(), Some("EVO1" | "EVO2"));
        for (i, c) in cuts.iter().enumerate() {
            let on = if evo { setup.evo.tread as usize == i } else { setup.tire_cut as usize == i };
            if ring(ui, &format!("garage.cut.{i}"), *c, ends.get(i).copied().unwrap_or(c[0] + 13.0), on, radio) {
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
    }

    fn keep(&self, ctx: &mut MenuContext, setup: Setup, before: &Setup) {
        if &setup != before {
            ctx.data.profiles.current_driver_mut().garage = setup;
            ctx.data.dirty.profiles = true;
        }
    }

    /// The modern stage (OMC only, user 2026-12-14): one box headed "<game> setup"; an MTM truck's tire cut and
    /// suspension each in a box, an Evolution vehicle's tire type and sliders, a CPR car's wings, suspension and car;
    /// the transfer gear in its own box along the bottom for all.
    fn modern(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Garage", backdrop: Some("GARAGE"), current: Some(BarAction::Garage), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut setup = ctx.data.profiles.current_driver().garage.clone();
        let before = setup.clone();
        ui.panel(MAIN_BOX);
        let header = ctx.t("<<1>> setup", &[omc_rules::menu_data::track_game_name(&self.kind)]);
        ui.text(FontKind::Bold, MAIN_BOX[0] + 12.0, MAIN_BOX[1] + 6.0, &header, colors::GOLD);
        match self.game.as_deref() {
            Some("EVO1" | "EVO2") => evo_modern(ui, ctx, &mut setup),
            Some("CPR") => cpr_modern(ui, ctx, &mut setup),
            _ => {
                // The tire cut and the suspension, each set of rings on a half circle in its box, the names following
                // it on the right.
                let ((off, radius), names_at) = (RING_ARC, |c: &[f32; 2], ui: &Ui, n: &str| [c[0] + 21.0, c[1] - 9.0, ui.text_width(FontKind::Label, &ctx.tr(n).to_uppercase()), 18.0]);
                let place = |b: [f32; 4]| arc(3, [b[0] + off[0], b[1] + off[1]], radius, 128.0, 232.0);
                let (cuts, susp) = (place(LEFT_BOX), place(RIGHT_BOX));
                ui.section_box(LEFT_BOX);
                ui.section_box(RIGHT_BOX);
                let mut labels: Vec<(&str, [f32; 4])> = vec![("Tire Cut", [LEFT_BOX[0], LEFT_BOX[1] + 6.0, LEFT_BOX[2], 18.0]), ("Suspension", [RIGHT_BOX[0], RIGHT_BOX[1] + 6.0, RIGHT_BOX[2], 18.0])];
                labels.extend(cuts.iter().zip(TIRE_CUTS).map(|(c, n)| (n, names_at(c, ui, n))));
                labels.extend(susp.iter().zip(SUSPENSIONS).map(|(c, n)| (n, names_at(c, ui, n))));
                for (text, r) in &labels {
                    stage_label(ui, ctx, text, *r);
                }
                let label_end = |r: [f32; 4]| r[0] + r[2];
                let ends: Vec<_> = cuts.iter().zip(TIRE_CUTS).map(|(c, n)| label_end(names_at(c, ui, n))).collect();
                self.cut_rings(ui, &mut setup, &cuts, &ends, None);
                for (i, c) in susp.iter().enumerate() {
                    if ring(ui, &format!("garage.susp.{i}"), *c, label_end(names_at(c, ui, SUSPENSIONS[i])), setup.suspension as usize == i, None) {
                        setup.suspension = i as u8;
                    }
                }
            }
        }
        // The transfer gear: its name, the slider, the reading.
        let t = TRANSFER_BOX;
        ui.section_box(t);
        stage_label(ui, ctx, "Transfer Gear", [t[0] + 8.0, t[1], 140.0, t[3]]);
        transfer_slider(ui, ctx, &mut setup, [t[0] + 160.0, t[1] + 10.0, 280.0, 22.0]);
        let summary = garage_summary(&setup).to_lowercase();
        ui.text_in_shadowed(FontKind::Bold, [t[0] + 450.0, t[1] + 6.0, t[2] - 458.0, 30.0], &summary, colors::WHITE, Align::Centre, SOFT_SHADOW);
        self.keep(ctx, setup, &before);
        Nav::Stay
    }
}

/// A 4x4 Evolution tread: the tire cut follows it where MTM has one.
fn set_tread(setup: &mut Setup, i: usize) {
    setup.evo.tread = i as u8;
    if i <= 2 {
        setup.tire_cut = i as u8;
    }
}

fn evo_defaults(setup: &mut Setup) {
    setup.evo = DEFAULT_EVO_GARAGE;
    setup.tire_cut = setup.evo.tread.min(2);
}

/// The Evo garage's five sliders from `y` in `r`, each with its reading, its two ends and Stock where it has one.
fn evo_sliders(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4], mut y: f32) {
    let x0 = r[0] + 10.0;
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
}

/// `evoPanel`: the 4x4 Evolution garage, the tire type and the game's five sliders with their readings.
fn evo_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    ui.panel(r);
    let (x0, mut y) = (r[0] + 10.0, r[1] + 6.0);
    ui.text(FontKind::Bold, x0, y, &ctx.tr("4x4 Evolution settings"), colors::GOLD);
    y += 18.0;
    ui.text(FontKind::Body, x0, y + 3.0, &ctx.tr("Tire Type"), colors::WHITE);
    for (i, t) in EVO_TREADS.iter().enumerate() {
        let b = [r[0] + 120.0 + i as f32 * 62.0, y, 58.0, 18.0];
        let style = if setup.evo.tread as usize == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("garage.tread.{i}"), b, &ctx.tr(t), style, true) {
            set_tread(setup, i);
        }
    }
    evo_sliders(ui, ctx, setup, r, y + 24.0);
    if ui.button("garage.evo.default", [x0, r[1] + r[3] - 26.0, 120.0, 20.0], &ctx.tr("Default Settings"), ButtonStyle::Normal, true) {
        evo_defaults(setup);
    }
    if !matches!(physics_id(ctx).as_str(), "auto" | "evo1" | "evo2") {
        ui.paragraph(FontKind::Small, [x0 + 128.0, r[1] + r[3] - 28.0, r[2] - 148.0, 28.0], &ctx.tr("Used when the race runs on a 4x4 Evolution physics model (Options, Physics)."), colors::MUTED);
    }
}

/// The physics note in the header's free right part (modern stage).
fn header_note(ui: &mut Ui, ctx: &MenuContext, from: f32, note: &str) {
    let r = [from, MAIN_BOX[1] + 2.0, MAIN_BOX[0] + MAIN_BOX[2] - 12.0 - from, 28.0];
    ui.paragraph(FontKind::Small, r, &ctx.tr(note), colors::MUTED);
}

/// The Evo garage on the modern stage: the tire type and Default Settings in one box, the sliders in another.
fn evo_modern(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    let tread_box = [32.0, 90.0, 576.0, 32.0];
    let slider_box = [32.0, 128.0, 576.0, 190.0];
    ui.section_box(tread_box);
    ui.section_box(slider_box);
    stage_label(ui, ctx, "Tire Type", [tread_box[0] + 8.0, tread_box[1], 100.0, tread_box[3]]);
    for (i, t) in EVO_TREADS.iter().enumerate() {
        let b = [tread_box[0] + 120.0 + i as f32 * 76.0, tread_box[1] + 6.0, 70.0, 20.0];
        let style = if setup.evo.tread as usize == i { ButtonStyle::Primary } else { ButtonStyle::Normal };
        if ui.button(&format!("garage.tread.{i}"), b, &ctx.tr(t), style, true) {
            set_tread(setup, i);
        }
    }
    let label = ctx.tr("Default Settings");
    let w = ui.text_width(FontKind::Body, &label) + 24.0;
    if ui.button("garage.evo.default", [tread_box[0] + tread_box[2] - 8.0 - w, tread_box[1] + 5.0, w, 22.0], &label, ButtonStyle::Normal, true) {
        evo_defaults(setup);
    }
    evo_sliders(ui, ctx, setup, slider_box, slider_box[1] + 8.0);
    if !matches!(physics_id(ctx).as_str(), "auto" | "evo1" | "evo2") {
        header_note(ui, ctx, 300.0, "Used when the race runs on a 4x4 Evolution physics model (Options, Physics).");
    }
}

/// One CPR slider row at `(x, y)`, `w` wide: its name in `cols[0]`, the slider, the reading in `cols[1]`.
#[allow(clippy::too_many_arguments)]
fn cpr_row(ui: &mut Ui, ctx: &MenuContext, s: &omc_rules::cpr_garage::CprSlider, current: &mut omc_rules::cpr_garage::CprSetup, x: f32, y: f32, w: f32, lh: f32, cols: [f32; 2]) {
    let v = (s.get)(current);
    ui.text_in(FontKind::Small, [x, y, cols[0], lh], &ctx.tr(s.label), colors::WHITE, Align::Left);
    let mut val = v;
    if ui.slider(&format!("garage.cpr.{}", s.id), [x + cols[0] + 2.0, y + 1.0, w - cols[0] - 2.0 - cols[1] - 2.0, lh - 2.0], s.min, s.max, s.step, &mut val, true) {
        (s.set)(current, val);
    }
    ui.text_in(FontKind::Small, [x + w - cols[1], y, cols[1], lh], &(s.show)((s.get)(current)), colors::GOLD, Align::Right);
}

/// The differential and the tires at `(x, y)`, `w` wide; returns the bottom. The choices in the labels' font.
fn cpr_choices(ui: &mut Ui, ctx: &MenuContext, current: &mut omc_rules::cpr_garage::CprSetup, x: f32, mut y: f32, w: f32) -> f32 {
    use omc_rules::cpr_garage::*;
    let strings = ctx.strings;
    let choice = |ui: &mut Ui, key: &str, label: &str, options: &[(f64, &str)], value: f64, y: f32| -> Option<f64> {
        ui.text_in(FontKind::Small, [x, y, 74.0, 20.0], &strings.tr(label), colors::WHITE, Align::Left);
        let labels: Vec<String> = options.iter().map(|o| strings.tr(o.1)).collect();
        let mut i = options.iter().position(|o| o.0 == value).unwrap_or(0);
        ui.select_in(key, [x + 76.0, y, w - 76.0, 20.0], &labels, &mut i, true, None, FontKind::Small).then(|| options[i].0)
    };
    if let Some(d) = choice(ui, "garage.cpr.diff", "Differential", &CPR_DIFFERENTIALS, current.differential_type, y) {
        current.differential_type = d;
    }
    y += 24.0;
    if let Some(c) = choice(ui, "garage.cpr.tires", "Tires", &CPR_COMPOUNDS, current.tire_compound[0], y) {
        current.tire_compound = [c; 4];
    }
    y + 20.0
}

/// A `.gar` the player opened becomes the car's setup.
fn cpr_take_file(ctx: &mut MenuContext, setup: &mut Setup) {
    use omc_rules::cpr_garage::*;
    if let Some(f) = ctx.take_file("cpr-gar") {
        if let Some(loaded) = cpr_setup_from_gar(&f.bytes) {
            setup.cpr = Some(cpr_setup_value(&loaded));
        }
    }
}

/// Load Settings, Save Settings and Default Settings from `x` on the row at `y`, a button that would pass `right` going
/// to the next row; returns the last row's right end. Each button as wide as its label in the buttons' own font.
#[allow(clippy::too_many_arguments)]
fn cpr_buttons(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, current: &omc_rules::cpr_garage::CprSetup, left: f32, mut y: f32, h: f32, right: f32) -> f32 {
    use omc_rules::cpr_garage::*;
    let mut x = left;
    for (key, tag) in [("load", "Load Settings"), ("save", "Save Settings"), ("default", "Default Settings")] {
        let label = ctx.tr(tag);
        let w = ui.text_width(FontKind::Body, &label) + 20.0;
        if x > left && x + w > right {
            (x, y) = (left, y + h + 6.0);
        }
        if ui.button(&format!("garage.cpr.{key}"), [x, y, w, h], &label, ButtonStyle::Normal, true) {
            match key {
                "load" => ctx.actions.push(crate::bitmap::context::MenuAction::OpenFile { purpose: "cpr-gar", title: "Load Settings", extensions: &["gar", "GAR", "txt"] }),
                "save" => ctx.actions.push(crate::bitmap::context::MenuAction::SaveFile {
                    title: "Save Settings",
                    name: "openmtm2.gar".into(),
                    bytes: cpr_setup_to_gar(Some(current)).into_bytes(),
                    extensions: &["gar"],
                }),
                _ => setup.cpr = None,
            }
        }
        x += w + 6.0;
    }
    x
}

/// `cprPanel`: a CART Precision Racing car's setup, the parts the CPR model uses, as sliders and choices, and the
/// game's `.gar` files to load and save. Untouched, the car runs the stock setup; the first change makes it the
/// player's. Two columns, to hold in the art's free part what the page scrolls.
fn cpr_panel(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup, r: [f32; 4]) {
    use omc_rules::cpr_garage::*;
    cpr_take_file(ctx, setup);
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
        cpr_row(ui, ctx, s, &mut current, x, y[c], col_w, lh, [74.0, 48.0]);
        y[c] += lh;
    }
    // The differential and the tires, under the car's sliders.
    cpr_choices(ui, ctx, &mut current, r[0] + 16.0 + col_w, y[1] + 4.0, col_w);
    if current != before {
        setup.cpr = Some(cpr_setup_value(&current));
    }
    // The game's setups: a `.gar` in, or the car's setup out as one; Default Settings is the stock setup again.
    let by = r[1] + r[3] - 24.0;
    let bx = cpr_buttons(ui, ctx, setup, &current, r[0] + 8.0, by, 20.0, f32::MAX);
    if !matches!(physics_id(ctx).as_str(), "auto" | "track" | "cpr") {
        ui.paragraph(
            FontKind::Small,
            [bx + 4.0, by - 4.0, r[0] + r[2] - bx - 10.0, 28.0],
            &ctx.tr("Used when the race runs on the CART Precision Racing physics model (Options, Physics)."),
            colors::MUTED,
        );
    }
}

/// The CPR garage on the modern stage: the wings, the suspension and the car each in a box, the `.gar` buttons in the
/// car's box under its choices, the physics note in the header.
fn cpr_modern(ui: &mut Ui, ctx: &mut MenuContext, setup: &mut Setup) {
    use omc_rules::cpr_garage::*;
    cpr_take_file(ctx, setup);
    let mut current = clean_cpr_setup(setup.cpr.as_ref()).unwrap_or_else(stock_cpr_setup);
    let before = current.clone();
    let (lh, top) = (16.0, 24.0);
    let count = |g: &str| CPR_GARAGE_SLIDERS.iter().filter(|s| s.group == g).count() as f32;
    let wings_h = top + count("Wings") * lh + 6.0;
    let boxes = [("Wings", [LEFT_BOX[0], LEFT_BOX[1], LEFT_BOX[2], wings_h]), ("Suspension", [LEFT_BOX[0], LEFT_BOX[1] + wings_h + 6.0, LEFT_BOX[2], LEFT_BOX[3] - wings_h - 6.0]), ("Car", RIGHT_BOX)];
    for (group, b) in &boxes {
        ui.section_box(*b);
        stage_label(ui, ctx, group, [b[0], b[1] + 3.0, b[2], 18.0]);
    }
    let mut bottom = 0.0;
    for (group, b) in &boxes {
        let mut y = b[1] + top;
        for s in CPR_GARAGE_SLIDERS.iter().filter(|s| s.group == *group) {
            cpr_row(ui, ctx, s, &mut current, b[0] + 10.0, y, b[2] - 20.0, lh, [104.0, 64.0]);
            y += lh;
        }
        bottom = y;
    }
    let car = RIGHT_BOX;
    let after = cpr_choices(ui, ctx, &mut current, car[0] + 10.0, bottom + 8.0, car[2] - 20.0);
    if current != before {
        setup.cpr = Some(cpr_setup_value(&current));
    }
    // The game's setups at the car box's foot: Load and Save on one row, Default Settings under them when the row
    // has no room for it.
    let (h, gap) = (22.0, 6.0);
    let y = (car[1] + car[3] - 10.0 - 2.0 * h - gap).max(after + 8.0);
    cpr_buttons(ui, ctx, setup, &current, car[0] + 10.0, y, h, car[0] + car[2] - 10.0);
    if !matches!(physics_id(ctx).as_str(), "auto" | "track" | "cpr") {
        header_note(ui, ctx, 300.0, "Used when the race runs on the CART Precision Racing physics model (Options, Physics).");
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
    fn garage_rings_are_silent_on_hover_and_play_the_air_tool_on_press() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Input, StageMap, UiState};
        for skin in [Skin::Classic, Skin::Modern] {
            for pressed in [false, true] {
                let mut state = UiState::default();
                let input = Input { pointer: Some([530.0, 46.0]), pressed, ..Default::default() };
                let mut out = DrawList::default();
                let fonts = Default::default();
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), skin);
                assert_eq!(ring(&mut ui, "garage.cut.0", TIRE_CUT_DOTS[0], CUT_ENDS[0], false, None), pressed);
                ui.finish();
                assert_eq!(state.sounds, if pressed { vec![("RADIOOFF", 0.6)] } else { vec![] });
            }
        }
    }

    #[test]
    fn classic_arrows_step_the_transfer_gear_and_stop_at_the_ends() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Input, StageMap, UiState};
        let mut h = Harness::new();
        let mut setup = h.data.profiles.current_driver().garage.clone();
        let mut state = UiState::default();
        for (start, x, expected) in [(1500, 50.0, 1600), (1500, 318.0, 1400), (2000, 50.0, 2000), (600, 318.0, 600)] {
            setup.transfer_setting = start;
            for down in [true, false] {
                let input = Input { pointer: Some([x, 355.0]), pressed: down, down, ..Default::default() };
                let mut out = DrawList::default();
                let fonts = Default::default();
                let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
                h.with(&NetView::default(), |ctx| transfer_slider(&mut ui, ctx, &mut setup, SLIDER_RECT));
                ui.finish();
                assert_eq!(setup.transfer_setting, if down { start } else { expected });
            }
        }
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
