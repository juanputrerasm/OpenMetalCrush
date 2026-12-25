//! The Hall of Fame, ported from OpenMTM2 `src/ui/screens/hall.js`: one track's board under the six columns printed
//! on the art, the picked entry's driver, truck and figures, and its truck crowned in the preview opening. The
//! tournaments that were finished are listed after the tracks.

use super::results::{short_time, winner_color, winner_stat};
use super::Screen;
use crate::bitmap::context::{MenuContext, PreviewRequest};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, FontKind, Ui, HARD_SHADOW};
use omc_rules::hall_of_fame::{top_for, tournament_boards, TOURNAMENT_MODE};
use omc_rules::race_setup::{format_race_time, ordinal};
use omc_rules::winners::DIFFICULTIES;

pub struct Hall {
    /// `(track key, name, mode)` of each board.
    boards: Vec<(String, String, String)>,
    track: usize,
    selected: usize,
    /// Scroll the selected row into view on the first frame (opened on a race's place).
    reveal: bool,
}

impl Hall {
    /// `open_track`: the board to open (a track key, or none for the last track used); `selected`: the row to highlight.
    pub fn new(ctx: &mut MenuContext, open_track: Option<&str>, selected: Option<usize>) -> Hall {
        let mut boards: Vec<(String, String, String)> = ctx.catalog.tracks.iter().map(|t| (t.key().to_string(), t.name.clone(), t.race_type.clone())).collect();
        let tournament = ctx.tr("tournament");
        boards.extend(tournament_boards(&ctx.data.hall).into_iter().map(|(k, n)| (k, format!("{n} ({tournament})"), TOURNAMENT_MODE.to_string())));
        let last = ctx.data.extra_str("lastTrack");
        let track = open_track
            .and_then(|wanted| boards.iter().position(|b| b.0.eq_ignore_ascii_case(wanted)))
            .or_else(|| boards.iter().position(|b| Some(&b.0) == last.as_ref()))
            .unwrap_or(0);
        Hall { boards, track, selected: selected.unwrap_or(0), reveal: true }
    }
}

impl Screen for Hall {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let out = frame(ui, ctx, &FrameSpec { title: "Hall Of Fame", backdrop: Some("HALLFAME"), bar: Bar::Hall, labels: &[("Tracks", [26.0, 404.0, 54.0, 20.0])], ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let names: Vec<String> = self.boards.iter().map(|b| b.1.clone()).collect();
        if ui.select("hall.tracks", [82.0, 401.0, 181.0, 25.0], &names, &mut self.track, !names.is_empty()) {
            self.selected = 0;
            ui.scroll_list_to("hall.table", 0);
        }
        let Some((file, _, mode)) = self.boards.get(self.track).cloned() else { return Nav::Stay };
        let rows = top_for(&ctx.data.hall, &file, &mode);
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        let skill = |ctx: &MenuContext, d: i32| usize::try_from(d).ok().and_then(|d| DIFFICULTIES.get(d)).map(|s| ctx.tr(s)).unwrap_or_default();
        let time = |seconds: f64| {
            let text = format_race_time(seconds);
            if out.art { short_time(&text).to_owned() } else { text }
        };
        let cells: Vec<Vec<String>> = rows
            .iter()
            .enumerate()
            .map(|(i, e)| {
                vec![
                    ctx.tr(&ordinal(i as u32 + 1)),
                    e.name.clone(),
                    ctx.catalog.truck_name(&e.truck),
                    skill(ctx, e.difficulty),
                    if e.points > 0.0 { (e.points as i64).to_string() } else { String::new() },
                    if e.time > 0.0 { time(e.time) } else { String::new() },
                ]
            })
            .collect();
        let entry = rows.get(self.selected).map(|e| (*e).clone());
        let table = [29.0, 264.0, 582.0, 124.0];
        if !out.art {
            ui.panel(table);
            let heads = ["Place", "Player", "Truck", "Skill Level", "Points", "Time"];
            let mut x = table[0] + 3.0;
            // `.stage-modern .hall-results th`: 9 px, bold, gold.
            for (h, w) in heads.iter().zip([54.0, 120.0, 149.0, 125.0, 60.0, 80.0]) {
                ui.text(FontKind::PxBold(9), x, table[1] - 12.0, &ctx.tr(h), colors::GOLD);
                x += w;
            }
        }
        let widths = [54.0, 120.0, 149.0, 125.0, 60.0];
        let reveal = std::mem::take(&mut self.reveal);
        let ev = if out.art {
            let mut icon = |k: usize| ctx.art.ui_image(&format!("RESULT{}", k + 1));
            ui.list_rows(FontKind::Px(12), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, Some(&mut icon))
        } else {
            ui.list_rows(FontKind::Px(11), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, None)
        };
        if let Some(k) = ev.clicked {
            self.selected = k;
        }
        if let Some(e) = entry {
            // `.stage-panel-hallInfo` and `.stage-panel-hallStats`: 15 px Arial on 25 px lines in the Winner's Circle's
            // yellow, the labels white (hall.js `showSelected`).
            let yellow = winner_color(out.art);
            let (font, lh) = (FontKind::ArialPx(15, false), 25.0);
            for (i, line) in [e.name.clone(), ctx.catalog.truck_name(&e.truck), skill(ctx, e.difficulty)].iter().enumerate() {
                ui.text_shadowed(font, 62.0, 137.0 + i as f32 * lh, line, yellow, HARD_SHADOW);
            }
            winner_stat(ui, font, [227.0, 137.0], &ctx.tr("Points"), &(e.points as i64).to_string(), yellow);
            let t = if e.time > 0.0 { time(e.time) } else { String::new() };
            winner_stat(ui, font, [227.0, 137.0 + 2.0 * lh], &ctx.tr("Time"), &t, yellow);
            if !e.truck.is_empty() {
                ctx.preview = Some(PreviewRequest { truck: e.truck.clone(), rect: if out.art { [397.0, 74.0, 194.0, 145.0] } else { [398.0, 75.0, 194.0, 146.0] }, mode: "crown", control: Default::default() });
            }
        }
        Nav::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::net_kit::test_support::Harness;
    use omc_rules::catalog::CatalogTrack;

    #[test]
    fn opens_the_board_and_row_it_was_given() {
        let mut h = Harness::new();
        h.catalog.tracks = vec![
            CatalogTrack { file: "TPARK.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() },
            CatalogTrack { file: "OTHER.SIT".into(), name: "Other".into(), race_type: "rally".into(), ..Default::default() },
        ];
        h.data.set_extra("lastTrack", serde_json::Value::String("OTHER.SIT".into()));
        let net = NetView::default();
        let (hall, _) = h.with(&net, |ctx| Hall::new(ctx, Some("TPARK.SIT"), Some(4)));
        assert_eq!((hall.track, hall.selected, hall.reveal), (0, 4, true));
        let (hall, _) = h.with(&net, |ctx| Hall::new(ctx, None, None));
        assert_eq!((hall.track, hall.selected), (1, 0));
    }
}
