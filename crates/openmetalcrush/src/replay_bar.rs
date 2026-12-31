//! The instant replay's controls' bar, ported from OpenMTM2 `src/ui/screens/replay.js` (`controls`: the VCR's buttons,
//! `scrub`, `time`, `speed`, `truckSelect`, `viewSelect`, Free camera, `freeLookToggle`, Save, Save to classic MTM2 and
//! Close, each button's title its tooltip) in its look (`styles/screens.css` `.replay-controls`: a bar along the bottom
//! of the view in rgba(8, 10, 8, 0.78), its controls 6 px apart and wrapping, 6 px by 10 px in, the text 13 px
//! semibold in #e8e8e8, a button or a list 3 px by 8 px in; `.replay-scrub` 200 px, at least 120; `.replay-time` and
//! `.replay-speed` 4.5 em wide; `styles/base.css` `button`). Drawn with egui over the replay as the pause menu is
//! (`pause_menu`); what is clicked comes back as `ReplayAction`s for `replay::ReplayView::act`.

use egui::{Align2, Color32, CornerRadius, Id, RichText, Stroke, Vec2};
use omc_rules::cameras::{camera_display_name, CAMERA_MODES};
use omc_rules::strings::Strings;

/// What a control asks of the replay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayAction {
    /// To the start (Home).
    ToStart,
    /// Rewind (R).
    Rewind,
    /// Frame back (,).
    FrameBack,
    /// Play or pause (Space).
    PlayPause,
    /// Frame forward (.).
    FrameForward,
    /// Fast forward (F).
    FastForward,
    /// To the end (End).
    ToEnd,
    /// Slower ([).
    Slower,
    /// Faster (]).
    Faster,
    /// The position slider moved to this share of the film, 0 to 1000 (`scrub`'s `input`).
    Seek(f64),
    /// The Truck list: the camera on this truck.
    Truck(usize),
    /// The Camera list: this view.
    Camera(u32),
    /// Free camera (B).
    FreeCamera,
    /// Free mouse look ticked or not.
    FreeLook(bool),
    /// Save: the whole replay.
    Save,
    /// Save to classic MTM2: the last 2240 records.
    SaveClassic,
    /// Hide the bar (H).
    Hide,
    /// Close (Esc).
    Close,
}

/// What the bar shows this frame.
#[derive(Debug, Clone, Default)]
pub struct BarState {
    pub playing: bool,
    pub rate: f64,
    pub clock: f64,
    pub duration: f64,
    /// The truck the camera is on, and the list's lines (`1. Mark, Bigfoot`).
    pub focus: usize,
    pub trucks: Vec<String>,
    /// The view.
    pub view: u32,
    /// Options' "Free mouse look" (`replayFreeLook`).
    pub free_look: bool,
    /// The bar is hidden (Hide, or H): nothing is drawn of it.
    pub hidden: bool,
}

/// The play button's face (`refreshButtons`): pause while it plays, play while it does not.
pub fn play_face(playing: bool) -> &'static str {
    if playing { "\u{23f8}" } else { "\u{25b6}" }
}

/// The speed shown (`refreshButtons`): the way and the rate while it plays ("▶ 1x", "◀ 0.5x"), else "paused".
pub fn speed_text(playing: bool, rate: f64, tr: &dyn Fn(&str) -> String) -> String {
    if playing {
        format!("{} {}x", if rate < 0.0 { "\u{25c0}" } else { "\u{25b6}" }, rate.abs())
    } else {
        tr("paused")
    }
}

/// The position slider's value for the film's clock (the loop's `scrub.value`), 0 to 1000.
pub fn scrub_value(clock: f64, duration: f64) -> f64 {
    (clock / duration.max(1e-6) * 1000.0).round()
}

/// The VCR's buttons before the slider, in order: face, title (a message tag), action. The play button's face is
/// `play_face`'s.
pub fn vcr_buttons(playing: bool) -> [(&'static str, &'static str, ReplayAction); 9] {
    [
        ("\u{23ee}", "To the start (Home)", ReplayAction::ToStart),
        ("\u{23ea}", "Rewind (R)", ReplayAction::Rewind),
        ("\u{25c0}|", "Frame back (,)", ReplayAction::FrameBack),
        (play_face(playing), "Play or pause (Space)", ReplayAction::PlayPause),
        ("|\u{25b6}", "Frame forward (.)", ReplayAction::FrameForward),
        ("\u{23e9}", "Fast forward (F)", ReplayAction::FastForward),
        ("\u{23ed}", "To the end (End)", ReplayAction::ToEnd),
        ("\u{2212}", "Slower ([)", ReplayAction::Slower),
        ("+", "Faster (])", ReplayAction::Faster),
    ]
}

/// The buttons after the lists, in order, the Free mouse look box between the first and the rest: label and title
/// (message tags), action.
pub const TAIL_BUTTONS: [(&str, &str, ReplayAction); 5] = [
    ("Free camera", "Fly the camera free, as a spectator (B)", ReplayAction::FreeCamera),
    (
        "Save",
        "Save the whole replay as a .rpl file with OpenMTM2's extra detail: OpenMTM2 and Community Patch 3 play it all back; Monster Truck Madness 2 itself cannot load one this long",
        ReplayAction::Save,
    ),
    ("Save to classic MTM2", "Save the last 2240 records as a .rpl file, as much as Monster Truck Madness 2 itself plays back", ReplayAction::SaveClassic),
    ("Hide", "Hide this bar (H); H shows it again", ReplayAction::Hide),
    ("Close", "Back (Esc)", ReplayAction::Close),
];

/// A piece of a face the bar paints: egui's own fonts have none of the VCR's signs (⏮ ⏪ ⏸ ▶ ⏩ ⏭ ◀, in the browser
/// the system's), so they are drawn as the shapes they are, in the text's colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Bar,
    Left,
    Right,
}

/// The signs a face is drawn with, or none for a face egui's fonts write ("−", "+").
pub fn signs_of(face: &str) -> Vec<Sign> {
    use Sign::*;
    let mut v = Vec::new();
    for c in face.chars() {
        match c {
            '\u{23ee}' => v.extend([Bar, Left, Left]),
            '\u{23ea}' => v.extend([Left, Left]),
            '\u{25c0}' => v.push(Left),
            '|' => v.push(Bar),
            '\u{23f8}' => v.extend([Bar, Bar]),
            '\u{25b6}' => v.push(Right),
            '\u{23e9}' => v.extend([Right, Right]),
            '\u{23ed}' => v.extend([Right, Right, Bar]),
            _ => return Vec::new(),
        }
    }
    v
}

/// Paint `signs` centred on `centre`, `h` points tall; their width.
fn paint_signs(painter: &egui::Painter, signs: &[Sign], centre: egui::Pos2, h: f32, color: Color32) -> f32 {
    let width = |s: &Sign| if *s == Sign::Bar { h * 0.28 } else { h * 0.8 };
    let gap = h * 0.12;
    let total: f32 = signs.iter().map(width).sum::<f32>() + gap * signs.len().saturating_sub(1) as f32;
    let (mut x, top, bottom) = (centre.x - total / 2.0, centre.y - h / 2.0, centre.y + h / 2.0);
    for s in signs {
        let w = width(s);
        match s {
            Sign::Bar => painter.rect_filled(egui::Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + w, bottom)), 0.0, color),
            Sign::Left => painter.add(egui::Shape::convex_polygon(vec![egui::pos2(x + w, top), egui::pos2(x, centre.y), egui::pos2(x + w, bottom)], color, Stroke::NONE)),
            Sign::Right => painter.add(egui::Shape::convex_polygon(vec![egui::pos2(x, top), egui::pos2(x + w, centre.y), egui::pos2(x, bottom)], color, Stroke::NONE)),
        };
        x += w + gap;
    }
    total
}

const BAR: Color32 = Color32::from_rgba_premultiplied(6, 8, 6, 199);
const BAR_TEXT: Color32 = Color32::from_rgb(0xe8, 0xe8, 0xe8);
const PANEL: Color32 = Color32::from_rgb(0x17, 0x1c, 0x21);
const PANEL_EDGE: Color32 = Color32::from_rgb(0x2a, 0x32, 0x3a);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xe4, 0xd8);
const ACCENT: Color32 = Color32::from_rgb(0xf2, 0xa5, 0x16);
/// The bar's text, 13 px.
const SIZE: f32 = 13.0;

/// What the bar did this frame: the controls used, and its height in points (the caption and the version mark sit over
/// it).
#[derive(Debug, Clone, Default)]
pub struct BarOut {
    pub actions: Vec<ReplayAction>,
    pub height: f32,
}

/// Draw the bar along the bottom of the window.
pub fn show(ctx: &egui::Context, strings: &Strings, s: &BarState) -> BarOut {
    let mut out = BarOut::default();
    if s.hidden {
        return out;
    }
    let screen = ctx.content_rect();
    let tr = |tag: &str| strings.tr(tag);
    let r = egui::Area::new(Id::unique("omc-replay-controls")).anchor(Align2::LEFT_BOTTOM, Vec2::ZERO).order(egui::Order::Middle).show(ctx, |ui| {
        egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(screen.width() - 20.0);
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
            let v = ui.visuals_mut();
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, PANEL_EDGE);
            v.widgets.inactive.weak_bg_fill = PANEL;
            v.widgets.hovered.weak_bg_fill = PANEL;
            v.widgets.active.weak_bg_fill = PANEL;
            v.override_text_color = Some(BAR_TEXT);
            ui.horizontal_wrapped(|ui| {
                let row = ui.ctx().fonts_mut(|f| f.row_height(&egui::FontId::proportional(SIZE)));
                let sign_h = (SIZE * 0.72).round();
                let button = |ui: &mut egui::Ui, face: &str, title: &str| {
                    let signs = signs_of(face);
                    let text = if signs.is_empty() { face } else { "" };
                    let mut b = egui::Button::new(RichText::new(text).size(SIZE).strong().color(TEXT)).fill(PANEL).stroke(Stroke::new(1.0, PANEL_EDGE)).corner_radius(CornerRadius::same(8));
                    if !signs.is_empty() {
                        let w: f32 = signs.iter().map(|s| if *s == Sign::Bar { 0.28 } else { 0.8 }).sum::<f32>() * sign_h + 0.12 * sign_h * (signs.len() - 1) as f32;
                        b = b.min_size(Vec2::new(w.ceil() + 16.0, row + 6.0));
                    }
                    let r = ui.add(b);
                    if !signs.is_empty() {
                        paint_signs(ui.painter(), &signs, r.rect.center(), sign_h, TEXT);
                    }
                    r.on_hover_text(tr(title)).clicked()
                };
                for (face, title, action) in vcr_buttons(s.playing) {
                    if button(ui, face, title) {
                        out.actions.push(action);
                    }
                }
                // The position, 0 to 1000 of the film: moved, the film goes there and stops.
                let mut at = scrub_value(s.clock, s.duration);
                ui.spacing_mut().slider_width = 200.0;
                let slider = ui.add(egui::Slider::new(&mut at, 0.0..=1000.0).step_by(1.0).show_value(false)).on_hover_text(tr("Position"));
                if slider.changed() {
                    out.actions.push(ReplayAction::Seek(at));
                }
                let em = SIZE * 4.5;
                ui.add_sized([em, row], egui::Label::new(RichText::new(omc_rules::race_setup::format_race_time(s.clock)).size(SIZE).strong()));
                // The speed: its way's sign painted, then the rate ("▶ 1x"), or "paused".
                let speed = speed_text(s.playing, s.rate, &tr);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(em, row), egui::Sense::hover());
                let mut chars = speed.chars();
                let (lead, rest) = match chars.next() {
                    Some(c @ ('\u{25b6}' | '\u{25c0}')) if s.playing => (signs_of(&c.to_string()), chars.as_str().to_string()),
                    _ => (Vec::new(), speed.clone()),
                };
                let mut x = rect.left();
                if !lead.is_empty() {
                    x += paint_signs(ui.painter(), &lead, egui::pos2(x + sign_h * 0.4, rect.center().y), sign_h, BAR_TEXT);
                }
                ui.painter().text(egui::pos2(x, rect.center().y), Align2::LEFT_CENTER, rest, egui::FontId::proportional(SIZE), BAR_TEXT);
                let shown = s.trucks.get(s.focus).cloned().unwrap_or_default();
                egui::ComboBox::from_id_salt("omc-replay-truck").selected_text(RichText::new(shown).size(SIZE).strong()).show_ui(ui, |ui| {
                    for (i, name) in s.trucks.iter().enumerate() {
                        if ui.selectable_label(i == s.focus, name.as_str()).clicked() {
                            out.actions.push(ReplayAction::Truck(i));
                        }
                    }
                })
                .response
                .on_hover_text(tr("Truck"));
                let view_name = CAMERA_MODES.iter().find(|m| m.id == s.view).map(|m| camera_display_name(m, strings)).unwrap_or_default();
                egui::ComboBox::from_id_salt("omc-replay-camera").selected_text(RichText::new(view_name).size(SIZE).strong()).show_ui(ui, |ui| {
                    for m in &CAMERA_MODES {
                        if ui.selectable_label(m.id == s.view, camera_display_name(m, strings)).clicked() {
                            out.actions.push(ReplayAction::Camera(m.id));
                        }
                    }
                })
                .response
                .on_hover_text(tr("Camera"));
                for (k, (label, title, action)) in TAIL_BUTTONS.iter().enumerate() {
                    if button(ui, &tr(label), title) {
                        out.actions.push(*action);
                    }
                    if k == 0 {
                        // Free mouse look on the outside cameras: off unless ticked.
                        let mut on = s.free_look;
                        let r = ui.checkbox(&mut on, RichText::new(tr("Free mouse look")).size(SIZE).strong()).on_hover_text(tr("The mouse looks round on the outside cameras"));
                        if r.changed() {
                            out.actions.push(ReplayAction::FreeLook(on));
                        }
                    }
                }
            });
        });
    });
    out.height = r.response.rect.height();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_has_replay_js_controls_in_order_with_their_titles() {
        let titles: Vec<&str> = vcr_buttons(true).iter().map(|b| b.1).collect();
        assert_eq!(
            titles,
            ["To the start (Home)", "Rewind (R)", "Frame back (,)", "Play or pause (Space)", "Frame forward (.)", "Fast forward (F)", "To the end (End)", "Slower ([)", "Faster (])"]
        );
        assert_eq!(vcr_buttons(true)[3].0, "\u{23f8}", "pause while it plays");
        assert_eq!(vcr_buttons(false)[3].0, "\u{25b6}", "play while it does not");
        let tail: Vec<&str> = TAIL_BUTTONS.iter().map(|b| b.0).collect();
        assert_eq!(tail, ["Free camera", "Save", "Save to classic MTM2", "Hide", "Close"]);
    }

    #[test]
    fn the_bar_lies_along_the_bottom_and_every_face_is_drawn() {
        let ctx = egui::Context::default();
        let strings = Strings::default();
        let s = BarState { playing: true, rate: 1.0, clock: 3.0, duration: 60.0, trucks: vec!["1. Mark, Bigfoot".into()], view: 2, ..Default::default() };
        for (w, h) in [(1280.0, 720.0), (640.0, 480.0)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut bar = BarOut::default();
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_pass(input, |ctx| bar = show(ctx, &strings, &s));
                out.textures_delta.clear();
            }
            let rect = ctx.memory(|m| m.area_rect(Id::unique("omc-replay-controls"))).expect("the bar");
            assert!((rect.bottom() - h).abs() < 1.0 && rect.left().abs() < 1.0 && rect.width() <= w + 1.0, "{w}x{h}: {rect:?}");
            assert!(bar.height > 20.0 && bar.height < h / 2.0, "{w}x{h}: {}", bar.height);
            assert!(bar.actions.is_empty());
        }
        // Hidden: nothing drawn, and the mark and the caption go down to the edge.
        let mut bar = BarOut { height: 1.0, ..Default::default() };
        let mut o = ctx.run_pass(egui::RawInput::default(), |ctx| bar = show(ctx, &strings, &BarState { hidden: true, ..s.clone() }));
        o.textures_delta.clear();
        assert_eq!(bar.height, 0.0);
        // Every face is painted, or written in egui's own fonts.
        for face in vcr_buttons(true).iter().map(|b| b.0).chain([play_face(false), "\u{25c0}", "\u{25b6}"]) {
            let written = ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(SIZE), face));
            assert!(written || !signs_of(face).is_empty(), "{face}");
        }
        assert_eq!(signs_of("\u{23ee}"), [Sign::Bar, Sign::Left, Sign::Left]);
        assert_eq!(signs_of("|\u{25b6}"), [Sign::Bar, Sign::Right]);
        assert!(signs_of("\u{2212}").is_empty() && signs_of("+").is_empty());
    }

    #[test]
    fn every_tag_is_in_the_spanish_table() {
        let es = include_str!("../../omc-rules/assets/lang/es.json");
        let mut tags: Vec<&str> = vcr_buttons(true).iter().map(|b| b.1).collect();
        for (label, title, _) in &TAIL_BUTTONS {
            tags.push(label);
            tags.push(title);
        }
        tags.extend(["Position", "paused", "Truck", "Camera", "Free mouse look", "The mouse looks round on the outside cameras", "Replay saved", "Press H to show the controls", "<<1>> of <<2>>"]);
        for tag in tags {
            let quoted = serde_json::to_string(tag).unwrap();
            assert!(es.contains(&format!("\"tag\": {quoted}")), "{tag}");
        }
    }

    #[test]
    fn the_speed_and_the_position_read_as_replay_js_writes_them() {
        let tr = |s: &str| s.to_string();
        assert_eq!(speed_text(true, 1.0, &tr), "\u{25b6} 1x");
        assert_eq!(speed_text(true, -0.25, &tr), "\u{25c0} 0.25x");
        assert_eq!(speed_text(false, 2.0, &tr), "paused");
        assert_eq!(scrub_value(30.0, 60.0), 500.0);
        assert_eq!(scrub_value(0.0, 0.0), 0.0);
        assert_eq!(omc_rules::race_setup::format_race_time(65.5), "01:05.50");
    }
}
