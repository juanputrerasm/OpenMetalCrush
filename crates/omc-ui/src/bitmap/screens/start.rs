//! The Start screen, ported from OpenMTM2 `src/ui/screens/start.js`: its four switches, the web page, the demo, the
//! Monster Manual and Driver Check-in, the bar's buttons in both skins (`frame` always answers `classic`, so start.js
//! drops its own row of buttons): hotspots on the art, the stage's buttons on the modern stage with Driver Check-in the
//! yellow one. The modern stage's photo is the browser build's own asset and is not drawn.

use super::Screen;
use crate::bitmap::context::{MenuContext, MenuAction};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{Ui, ButtonStyle};

pub struct Start;

impl Screen for Start {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let title = ctx.product.0.to_string();
        let out = frame(ui, ctx, &FrameSpec { title: &title, plain_title: true, backdrop: Some("START"), bar: Bar::Start, ..Default::default() });
        let options = ctx.tr("Options");
        let label = ctx.tr(if ctx.fullscreen { "Windowed" } else { "Fullscreen" });
        let right = 10.0 + ui.utility_rect(10.0, &options)[2] + 8.0;
        if ui.button("start.fullscreen", ui.utility_rect(right, &label), &label, ButtonStyle::Utility, true) {
            ctx.actions.push(MenuAction::ToggleFullscreen);
        }
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        Nav::Stay
    }
}
