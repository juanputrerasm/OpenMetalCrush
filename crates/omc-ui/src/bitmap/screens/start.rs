//! The Start screen, ported from OpenMTM2 `src/ui/screens/start.js`: its four switches, the web page, the demo, the
//! Monster Manual and Driver Check-in, the bar's buttons in both skins (`frame` always answers `classic`, so start.js
//! drops its own row of buttons): hotspots on the art, the stage's buttons on the modern stage with Driver Check-in the
//! yellow one. The modern stage's photo is the browser build's own asset and is not drawn.

use super::Screen;
use crate::bitmap::context::MenuContext;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::Ui;

pub struct Start;

impl Screen for Start {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let title = ctx.product.0.to_string();
        let out = frame(ui, ctx, &FrameSpec { title: &title, plain_title: true, backdrop: Some("START"), bar: Bar::Start, quit: true, ..Default::default() });
        if out.quit {
            return Nav::AskQuit;
        }
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        Nav::Stay
    }
}
