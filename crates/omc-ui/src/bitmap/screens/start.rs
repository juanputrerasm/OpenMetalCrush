//! The Start screen, ported from OpenMTM2 `src/ui/screens/start.js`: its four switches, the web page, the demo, the
//! Monster Manual and Driver Check-in, the bar's buttons in both skins (`frame` always answers `classic`, so start.js
//! drops its own row of buttons): hotspots on the art, the stage's buttons on the modern stage with Driver Check-in the
//! yellow one. The modern stage's photo is the browser build's own asset and is not drawn.

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{Align, ButtonStyle, FontKind, Ui, PRESS_SOUND};

#[derive(Default)]
pub struct Start {
    joke: bool,
    details: bool,
}

impl Screen for Start {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let blocked = ui.blocked;
        ui.blocked |= self.joke;
        let title = ctx.product.0.to_string();
        let out = frame(ui, ctx, &FrameSpec { title: &title, plain_title: true, backdrop: Some("START"), bar: Bar::Start, ..Default::default() });
        if out.art {
            let help = ctx.art.ui_image("HELPBTN");
            let style = if help.is_some() { ButtonStyle::Hotspot } else { ButtonStyle::Normal };
            if ui.button_art("start.help", ui.classic_corner(3), "?", style, true, PRESS_SOUND, help.as_ref()) {
                self.joke = true;
                self.details = true;
                ui.request_focus("joke.close");
            }
        }
        ui.blocked = blocked;
        if self.joke {
            if !blocked { self.dialog(ui, ctx); }
            return Nav::Stay;
        }
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        Nav::Stay
    }
}

impl Start {
    // A local parody of the old error dialog. The path and line are just text.
    fn dialog(&mut self, ui: &mut Ui, ctx: &MenuContext) {
        let gray = [192, 192, 192, 255];
        let black = [0, 0, 0, 255];
        let white = [255, 255, 255, 255];
        let font = FontKind::Px(12);
        let h = if self.details { 237.0 } else { 116.0 };
        let (x, y) = (153.0_f32, 121.0_f32);
        let r = |a, b, w, h| [x + a, y + b, w, h];
        let bevel = |ui: &mut Ui, rect: [f32; 4], inset: bool| {
            let [l, t, w, h] = rect;
            ui.fill(rect, gray);
            ui.frame_rect(rect, if inset { white } else { black });
            let edge = if inset { [90, 90, 90, 255] } else { white };
            ui.fill([l, t, w, 1.0], edge);
            ui.fill([l, t, 1.0, h], edge);
        };
        bevel(ui, r(0.0, 0.0, 333.0, h), false);
        ui.fill(r(2.0, 2.0, 329.0, 16.0), [0, 0, 128, 255]);
        ui.text_in(FontKind::PxBold(12), r(3.0, 2.0, 320.0, 16.0), &ctx.tr("Error"), white, Align::Left);
        bevel(ui, r(13.0, 29.0, 309.0, 52.0), true);
        ui.paragraph(font, r(16.0, 31.0, 302.0, 48.0), &ctx.tr("Anay Unexpecteday Erroray Ashay Occurreday. Ethay Equestedray actionay annotcay ebay ompletedcay."), black);
        if ui.button("joke.details", r(12.0, 87.0, 128.0, 24.0), "", ButtonStyle::Hotspot, true) {
            self.details = !self.details;
        }
        ui.fill(r(13.0, 92.0, 12.0, 12.0), white);
        ui.frame_rect(r(13.0, 92.0, 12.0, 12.0), black);
        if self.details { ui.text_in(font, r(12.0, 91.0, 14.0, 14.0), "x", black, Align::Centre); }
        ui.text_in(font, r(28.0, 87.0, 115.0, 24.0), &ctx.tr("Show Details"), black, Align::Left);
        let close = r(244.0, 88.0, 75.0, 23.0);
        bevel(ui, close, false);
        ui.text_in(font, close, &ctx.tr("Close"), black, Align::Centre);
        if ui.button("joke.close", close, "", ButtonStyle::Hotspot, true) || ui.back {
            ui.back = false;
            self.joke = false;
            ui.request_focus("start.help");
        }
        if self.details {
            ui.frame_rect(r(13.0, 121.0, 309.0, 109.0), white);
            ui.fill(r(21.0, 114.0, 128.0, 15.0), gray);
            ui.text_in(font, r(21.0, 114.0, 128.0, 15.0), &ctx.tr("Debugging information"), black, Align::Left);
            for (rect, text) in [
                (r(25.0, 133.0, 293.0, 34.0), ctx.tr("Have juan increase box count!")),
                (r(55.0, 172.0, 263.0, 20.0), r"D:\METAL\CRUSH2\core\Simobj.c".into()),
                (r(55.0, 202.0, 128.0, 20.0), "5576".into()),
                (r(250.0, 202.0, 68.0, 20.0), String::new()),
            ] {
                bevel(ui, rect, true);
                ui.text_in(font, rect, &text, black, Align::Left);
            }
            for (rect, label) in [(r(23.0, 172.0, 32.0, 20.0), "File"), (r(23.0, 202.0, 32.0, 20.0), "Line"), (r(191.0, 202.0, 59.0, 20.0), "ErrorCode")] {
                ui.text_in(font, rect, &ctx.tr(label), black, Align::Left);
            }
        }
    }
}
