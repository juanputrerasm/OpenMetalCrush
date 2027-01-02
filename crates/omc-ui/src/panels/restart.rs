//! The `omc watch` restart button (OMC only): a small corner button in the menus, over every panel, shown while the
//! watcher has a new build waiting (`OMC_WATCH_RESTART`). The player clicks it when ready.

use egui::{Align2, Color32, Context, Id, Margin, Order};
use omc_rules::strings::Strings;
use std::path::Path;

/// The exit status that asks `omc watch` to launch the new build again (matches `RESTART_EXIT` in `omc`).
pub const EXIT_CODE: i32 = 75;
/// Gap below the button, points.
const BOTTOM_GAP: f32 = 4.0;

/// Whether the `omc watch` marker offers the restart button: outside hidden runs, and only while the file exists.
pub fn marker_ready(hidden: bool, marker: Option<&Path>) -> bool {
    !hidden && marker.is_some_and(|p| p.is_file())
}

/// Shows "Restart for new version" left of the version mark, `right_offset` points from the right edge, above the
/// panels. True when clicked.
pub fn show(ctx: &Context, strings: &Strings, right_offset: f32) -> bool {
    let label = strings.tr("Restart for new version");
    let r = egui::Area::new(Id::unique("omc-restart-for-new-version"))
        .anchor(Align2::RIGHT_BOTTOM, [-right_offset, -BOTTOM_GAP])
        .order(Order::Tooltip)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(160))
                .stroke((1.0, Color32::from_gray(0x66)))
                .corner_radius(4.0)
                .inner_margin(Margin::symmetric(4, 3))
                .show(ui, |ui| {
                    ui.add(egui::Button::new(egui::RichText::new(label).color(Color32::WHITE)).fill(Color32::from_rgb(0xc6, 0x28, 0x28))).clicked()
                })
                .inner
        });
    r.inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_in_the_corner_and_reports_a_click() {
        let ctx = Context::default();
        let strings = Strings::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        let pass = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut clicked = false;
            let mut out = ctx.run_pass(input, |ctx| clicked = show(ctx, &strings, 170.0));
            out.textures_delta.clear();
            let rect = ctx.memory(|m| m.area_rect(Id::unique("omc-restart-for-new-version"))).expect("the button");
            (clicked, rect)
        };
        let mut rect = egui::Rect::NOTHING;
        for _ in 0..3 {
            let (clicked, r) = pass(Vec::new());
            assert!(!clicked);
            rect = r;
        }
        assert!((screen.right() - rect.right() - 170.0).abs() <= 1.0, "left of the version mark: {rect:?}");
        assert!((screen.bottom() - rect.bottom() - BOTTOM_GAP).abs() <= 1.0, "above the bottom edge: {rect:?}");
        let at = rect.center();
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let hovered = pass(vec![egui::Event::PointerMoved(at)]).0;
        let pressed = pass(vec![button(true)]).0;
        let released = pass(vec![button(false)]).0;
        let after = (0..3).any(|_| pass(Vec::new()).0);
        assert!(hovered || pressed || released || after, "a click on the button restarts");
    }

    #[test]
    fn marker_offers_the_button_outside_hidden_runs() {
        let marker = std::env::temp_dir().join(format!("omc-watch-restart-{}.marker", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        assert!(!marker_ready(false, Some(&marker)), "no marker, no button");
        assert!(!marker_ready(false, None), "not launched by omc watch");
        std::fs::write(&marker, "restart\n").unwrap();
        assert!(marker_ready(false, Some(&marker)), "the marker shows the button");
        assert!(!marker_ready(true, Some(&marker)), "hidden runs never offer it");
        std::fs::remove_file(&marker).unwrap();
        assert!(!marker_ready(false, Some(&marker)), "the watcher clearing a failed build hides it");
    }
}
