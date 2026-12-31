//! The frame around a menu screen in one of the two skins, ported from OpenMTM2 `src/ui/frame.js`.
//!
//! Classic: the original game's 640 x 480 screen. `UI\<backdrop>.BMP` fills the stage, the baked-in buttons along its
//! bottom are laid over with invisible hotspots, and the screen's content goes in panels on the art's own empty areas.
//! Modern: a plain stage that draws what the art would (the title, the labels baked into the art, the bottom bar's
//! buttons with their names). Without the backdrop the screen falls back to the modern skin. The stage scales to the
//! window. The headset button (Enter VR) shows when OpenXR or mock VR is available; the window button beside the X is
//! OMC's own full screen (F11 too).

use super::context::{MenuContext, MenuAction};
use super::draw::Image;
use super::ui::{colors, ButtonStyle, FontKind, Skin, Ui};
use std::sync::OnceLock;

/// Baked button rectangles `[x, y, w, h]` on the 640 x 480 art (`BUTTONS`).
pub fn button_rect(name: &str) -> [f32; 4] {
    match name {
        "driver" => [16.0, 410.0, 116.0, 40.0],
        "races" => [136.0, 410.0, 116.0, 40.0],
        "garage" => [256.0, 410.0, 114.0, 40.0],
        "multi" => [374.0, 410.0, 116.0, 40.0],
        "go" | "continue" | "back" => [508.0, 408.0, 118.0, 44.0],
        "hall" => [16.0, 408.0, 116.0, 44.0],
        "replay" => [136.0, 408.0, 116.0, 44.0],
        "again" => [256.0, 408.0, 116.0, 44.0],
        "aboutContinue" => [447.0, 402.0, 118.0, 42.0],
        "startDriver" => [506.0, 408.0, 122.0, 44.0],
        "startWeb" => [54.0, 406.0, 70.0, 50.0],
        "startDemo" => [208.0, 406.0, 64.0, 50.0],
        "startManual" => [376.0, 406.0, 64.0, 50.0],
        _ => [0.0; 4],
    }
}

/// A bottom bar (`BARS`): `(button, label, action, modern only)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    Main,
    Net,
    Hall,
    About,
    Tournament,
    Results,
    Start,
    /// A lone Back at the bottom right, where Continue is (the Monster Manual; OMC only, user 2026-12-03).
    Back,
    None,
}

/// What a bar button does (frame.js `navigate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarAction {
    Drivers,
    Races,
    Garage,
    Multi,
    Go,
    Back,
    Hall,
    Replay,
    Again,
    Continue,
    Tournament,
    Web,
    Demo,
    Manual,
}

pub fn bar_buttons(bar: Bar) -> &'static [(&'static str, &'static str, BarAction, bool)] {
    use BarAction::*;
    match bar {
        Bar::Main => &[("driver", "Driver Check-in", Drivers, false), ("races", "Races", Races, false), ("garage", "Garage", Garage, false), ("multi", "Multiplayer", Multi, false), ("go", "GO", Go, false)],
        Bar::Net => &[("driver", "Driver Check-in", Drivers, false), ("races", "Races", Races, false), ("garage", "Garage", Garage, false), ("multi", "Multiplayer", Multi, false)],
        Bar::Hall => &[("continue", "Continue", Back, false)],
        Bar::About => &[("aboutContinue", "Continue", Back, false)],
        Bar::Tournament => &[("hall", "Hall of Fame", Hall, false), ("replay", "Instant Replay", Replay, false), ("continue", "Continue", Tournament, false)],
        Bar::Results => &[("hall", "Hall of Fame", Hall, false), ("replay", "Instant Replay", Replay, false), ("again", "Race Again", Again, true), ("continue", "Continue", Continue, false)],
        Bar::Start => &[("startWeb", "Web Page", Web, false), ("startDemo", "Monster Demo", Demo, false), ("startManual", "Monster Manual", Manual, false), ("startDriver", "Driver Check-in", Drivers, false)],
        Bar::Back => &[("back", "Back", Back, false)],
        Bar::None => &[],
    }
}

/// A screen's frame.
pub struct FrameSpec<'a> {
    pub title: &'a str,
    /// `UI\<backdrop>.BMP`; `None` draws the modern stage in both skins.
    pub backdrop: Option<&'a str>,
    pub bar: Bar,
    /// Labels baked into the art, drawn by the modern stage: `(text, rect)`.
    pub labels: &'a [(&'a str, [f32; 4])],
    /// This screen's bar button, shown pressed on the modern stage.
    pub current: Option<BarAction>,
    pub plain_title: bool,
    /// Options in the top corner.
    pub options: bool,
    /// The bar's GO looks and is disabled (a mode the track cannot take).
    pub go_enabled: bool,
}

impl Default for FrameSpec<'_> {
    fn default() -> Self {
        FrameSpec { title: "", backdrop: None, bar: Bar::Main, labels: &[], current: None, plain_title: false, options: true, go_enabled: true }
    }
}

/// The frame as drawn: whether the art is up (the classic stage), and the bar button pressed.
pub struct FrameOut {
    pub art: bool,
    pub action: Option<BarAction>,
    pub back: bool,
}

/// The skin in force (`GameFeatures::classic_menus`).
pub fn skin_of(ctx: &MenuContext) -> Skin {
    if ctx.features.classic_menus(ctx.data.settings.skin) {
        Skin::Classic
    } else {
        Skin::Modern
    }
}

/// The modern stage's background (`.stage-modern`: a radial gradient from #2a3550 at 30% 20% through #151a26 at 55%
/// to #0b0d12), made once.
pub fn modern_backdrop() -> &'static Image {
    static IMG: OnceLock<Image> = OnceLock::new();
    IMG.get_or_init(|| {
        let (w, h) = (160u32, 120u32);
        let stops: [(f32, [f32; 3]); 3] = [(0.0, [42.0, 53.0, 80.0]), (0.55, [21.0, 26.0, 38.0]), (1.0, [11.0, 13.0, 18.0])];
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                // An ellipse 120% wide and 90% tall about (30%, 20%).
                let dx = (x as f32 / w as f32 - 0.3) / 1.2;
                let dy = (y as f32 / h as f32 - 0.2) / 0.9;
                let t = (dx * dx + dy * dy).sqrt().min(1.0);
                let (a, b) = if t <= stops[1].0 { (stops[0], stops[1]) } else { (stops[1], stops[2]) };
                let k = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
                for c in 0..3 {
                    rgba.push((a.1[c] + (b.1[c] - a.1[c]) * k).round() as u8);
                }
                rgba.push(255);
            }
        }
        Image::new(u64::MAX - 1, w, h, rgba)
    })
}

/// `.stage-label`: 700 12 px Arial, upper case, gold, centred in its box. A label wider than its box (a translation)
/// keeps the box's left edge and runs on to the right, so it never spreads back over the box or tick to its left.
/// Screens that draw boxes call it after them (the frame's labels go under everything).
pub fn stage_label(ui: &mut Ui, ctx: &MenuContext, text: &str, r: [f32; 4]) {
    let text = ctx.tr(text).to_uppercase();
    let (w, h) = (ui.text_width(FontKind::Label, &text), ui.line_height(FontKind::Label));
    let x = (r[0] + (r[2] - w) / 2.0).max(r[0]);
    ui.text_clipped(FontKind::Label, x.round(), (r[1] + (r[3] - h) / 2.0).round(), &text, colors::GOLD, None);
}

/// Where a screen's own corner button goes (`utility_rect`'s `right`): left of POD Manager (and Enter VR), however
/// long a language words them, and never nearer the corner than OpenMTM2's 96 px.
pub fn corner_right(ui: &Ui, ctx: &MenuContext) -> f32 {
    let mut right = vr_right(ui, ctx);
    if ctx.vr_available {
        right += ui.utility_rect(right, &vr_label(ctx))[2] + 8.0;
    }
    96f32.max(right)
}

/// Where Enter VR goes (`utility_rect`'s `right`): left of POD Manager.
fn vr_right(ui: &Ui, ctx: &MenuContext) -> f32 {
    10.0 + ui.utility_rect(10.0, &ctx.tr("POD Manager"))[2] + 8.0
}

/// The headset button's label: Enter VR, or Leave VR in the headset.
fn vr_label(ctx: &MenuContext) -> String {
    ctx.tr(if ctx.vr_active { "Leave VR" } else { "Enter VR" })
}

/// Draws the frame under the screen's content; the bar's action when one was pressed.
pub fn frame(ui: &mut Ui, ctx: &mut MenuContext, spec: &FrameSpec) -> FrameOut {
    let backdrop = if ui.skin == Skin::Classic { spec.backdrop.and_then(|b| ctx.art.ui_image(b)) } else { None };
    let art = backdrop.is_some();
    let show_pods = spec.options && matches!(spec.current, Some(BarAction::Drivers | BarAction::Races));
    if !art {
        ui.skin = Skin::Modern;
    }
    let was_under = std::mem::replace(&mut ui.under, true);
    match &backdrop {
        Some(img) => ui.picture(img, [0.0, 0.0, 640.0, 480.0]),
        None => {
            ui.picture(modern_backdrop(), [0.0, 0.0, 640.0, 480.0]);
            // `.stage-modern`: a 1 px #2c3346 border with 6 px corners.
            ui.round_box([0.0, 0.0, 640.0, 480.0], 6.0, 1.0, [0; 4], [0; 4], [0x2c, 0x33, 0x46, 255], None);
        }
    }
    ui.under = was_under;
    if !art {
        // `.stage-title` at (22, 14), `line-height: 1`, with its two shadows: 2 px of #3a5bbf and 4 px of black at 0.6.
        let title = ctx.tr(spec.title);
        let (mut font, title) = if spec.plain_title { (FontKind::TitlePlain, title) } else { (FontKind::Title, title.to_uppercase()) };
        // A title too long for the room left of the corner buttons (a translation) is drawn smaller to fit.
        let corner = if show_pods { ui.utility_rect(10.0, &ctx.tr("POD Manager"))[0] } else { ui.options_rect()[0] };
        let corner = if spec.bar == Bar::None { corner - 120.0 } else { corner };
        let room = corner - 22.0 - 12.0;
        let wide = ui.text_width(font, &title);
        if wide > room && room > 0.0 {
            font = FontKind::TitleAt(((40.0 * room / wide).floor() as u8).clamp(16, 40), !spec.plain_title);
        }
        let y = 14.0 + (40.0 - ui.line_height(font)) / 2.0;
        ui.text_clipped(font, 26.0, y + 4.0, &title, [0, 0, 0, 153], None);
        ui.text_clipped(font, 24.0, y + 2.0, &title, [0x3a, 0x5b, 0xbf, 255], None);
        ui.text_clipped(font, 22.0, y, &title, [0xe9, 0xee, 0xfc, 255], None);
        // `.stage-label`: 700 12 px Arial, upper case, centred in its box (a longer one overflows it, uncut).
        for (text, r) in spec.labels {
            stage_label(ui, ctx, text, *r);
        }
    }
    let mut action = None;
    for (button, label, act, modern_only) in bar_buttons(spec.bar) {
        if art && *modern_only {
            continue;
        }
        let current = art && spec.current == Some(*act);
        let enabled = (*act != BarAction::Go || spec.go_enabled) && !current;
        let ignition = match *button {
            "startWeb" => Some(62.0), "startDemo" => Some(214.0), "startManual" => Some(382.0), _ => None,
        };
        let sheet = if art {
            match *button {
                _ if ignition.is_some() => Some("SMREDBTN"),
                "driver" => Some("DRVRGBTN"), "races" => Some("RACESBTN"), "garage" => Some("GARAGBTN"),
                "multi" => Some("MULTIBTN"), "go" => Some("GOBTN"), "continue" | "aboutContinue" => Some("CONTBTN"),
                "hall" => Some("HALLGBTN"), "replay" => Some("REPLYBTN"), "startDriver" => Some("ODRIVBTN"),
                _ => None,
            }.and_then(|name| ctx.art.ui_image(name)).or_else(|| (*button == "hall").then(|| ctx.art.ui_image("HALLBTN")).flatten())
        } else { None };
        let style = if art && matches!(*button, "go" | "startDriver" | "hall") {
            ButtonStyle::AnimatedGo
        } else if art {
            ButtonStyle::Hotspot
        } else {
            ButtonStyle::Bar { current: spec.current == Some(*act), go: *button == "go", primary: *button == "startDriver" }
        };
        // The buttons' sounds (`data-menu-sound`): GO and Race Again GOOFF, the Web Page an ordinary press, the others
        // STARTOFF.
        let sound = match act {
            _ if art && ignition.is_some() => super::ui::IGNITION_SOUND,
            BarAction::Go | BarAction::Again => "GOOFF",
            BarAction::Web => super::ui::PRESS_SOUND,
            _ => "STARTOFF",
        };
        let mut rect = button_rect(button);
        if let Some(x) = ignition.filter(|_| art) {
            rect = [x, 405.0, 50.0, 50.0];
        } else if sheet.is_some() {
            let x = match *button { "driver" | "hall" => 17.0, "garage" => 255.0, "aboutContinue" => 449.0, _ => rect[0] };
            rect = [x, if *button == "aboutContinue" { 404.0 } else { 410.0 }, 115.0, 40.0];
            // Bilinear filtering spreads the bright baked bevel half a texel into the black gutter.
            // Cover it under the current tab without moving the sprite or its hit target.
            if current && matches!(*button, "driver" | "races" | "garage" | "multi") {
                ui.fill([x - 0.5, rect[1] - 0.5, rect[2] + 1.0, rect[3] + 1.0], [0, 0, 0, 255]);
            }
        }
        if ui.button_art(&format!("bar.{button}"), rect, &ctx.tr(label), style, enabled, sound, sheet.as_ref()) {
            action = Some(*act);
        }
    }
    // The window controls share a fixed row above Options.
    let exit = art.then(|| ctx.art.ui_image("EXITBTN")).flatten();
    let style = if exit.is_some() { ButtonStyle::Hotspot } else { ButtonStyle::Close };
    if ui.button_art("frame.quit", ui.quit_rect(), "X", style, true, super::ui::PRESS_SOUND, exit.as_ref()) {
        ui.quit = true;
    }
    if art {
        if let Some(img) = ctx.art.ui_image("MINIMIZE") {
            if ui.button_art("frame.minimize", ui.classic_corner(1), &ctx.tr("Minimize"), ButtonStyle::Hotspot, true, super::ui::PRESS_SOUND, Some(&img)) {
                ctx.actions.push(MenuAction::Minimize);
            }
        }
    }
    // Full screen or windowed, as F11.
    let window_label = ctx.tr(if ctx.fullscreen { "Windowed" } else { "Fullscreen" });
    let window = art.then(|| ctx.art.ui_image(if ctx.fullscreen { "RESTBTN" } else { "MAXBTN" })).flatten();
    let style = if window.is_some() { ButtonStyle::Hotspot } else { ButtonStyle::Window { fullscreen: ctx.fullscreen } };
    if ui.button_art("frame.window", ui.window_rect(), &window_label, style, true, super::ui::PRESS_SOUND, window.as_ref()) {
        ctx.actions.push(MenuAction::ToggleFullscreen);
    }
    let options = ctx.tr("Options");
    let options_art = (art && spec.options).then(|| ctx.art.ui_image("OPTNBTN")).flatten();
    if spec.options && ui.button_art("frame.options", ui.options_rect(), &options, ButtonStyle::Options, true, super::ui::PRESS_SOUND, options_art.as_ref()) {
        ctx.actions.push(MenuAction::OpenOptions);
    }
    let pods = ctx.tr("POD Manager");
    if show_pods && ui.button("frame.pods", ui.utility_rect(10.0, &pods), &pods, ButtonStyle::Utility, true) {
        ctx.actions.push(MenuAction::OpenPodManager);
    }
    // Enter VR left of POD Manager when a headset (or the mock one) is there (OMC only).
    if ctx.vr_available {
        let vr_label = vr_label(ctx);
        if ui.button("frame.vr", ui.utility_rect(vr_right(ui, ctx), &vr_label), &vr_label, ButtonStyle::Utility, true) {
            ctx.actions.push(MenuAction::ToggleVr);
        }
    }
    // The modern skin has a way back from a screen with no bottom bar.
    let mut back = false;
    // Left of POD Manager (and Enter VR), however long a language words them.
    let back_label = ctx.tr("Back");
    let back_right = if show_pods { corner_right(ui, ctx) } else { 10.0 };
    if !art && spec.bar == Bar::None && ui.button_sound("frame.back", ui.utility_rect(back_right, &back_label), &back_label, ButtonStyle::Utility, true, "STARTOFF") {
        back = true;
    }
    FrameOut { art, action, back }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars() {
        assert_eq!(bar_buttons(Bar::Main).len(), 5);
        assert_eq!(button_rect("go"), [508.0, 408.0, 118.0, 44.0]);
        // Race Again is the modern stage's own.
        assert!(bar_buttons(Bar::Results).iter().any(|b| b.0 == "again" && b.3));
        let img = modern_backdrop();
        assert_eq!((img.width, img.height, img.rgba[3]), (160, 120, 255));
    }
}
