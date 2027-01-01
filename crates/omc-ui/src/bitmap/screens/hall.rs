//! The Hall of Fame, ported from OpenMTM2 `src/ui/screens/hall.js`: one track's board under the six columns printed
//! on the art, the picked entry's driver, truck and figures, and its truck crowned in the preview opening. The
//! tournaments that were finished are listed after the tracks.

use super::results::{short_time, winner_color, winner_stat};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext, PreviewRequest};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, ButtonStyle, FontKind, Ui, HARD_SHADOW};
use omc_rules::hall_of_fame::{top_for, tournament_boards, TOURNAMENT_MODE};
use omc_rules::race_setup::{format_race_time, ordinal};
use omc_rules::settings::{physics_model, resolve_physics};
use omc_rules::weather::weather_name;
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

        let wanted = open_track.map(String::from).or_else(|| ctx.data.extra_str("lastTrack"));
        let track = wanted.and_then(|w| boards.iter().position(|b| b.0.eq_ignore_ascii_case(&w))).unwrap_or(0);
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
        let replay_id = entry.as_ref().and_then(|e| e.replay.clone()).filter(|id| ctx.data.has_hall_replay(id));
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
            ui.list_rows(FontKind::Px(12), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, Some(&mut icon), &[])
        } else {
            ui.list_rows(FontKind::Px(11), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, None, &[])
        };

        let mut play = ev.activated.is_some();
        if let Some(k) = ev.clicked.or(ev.activated) {
            self.selected = k;
        }
        let mut race = false;
        if let Some(e) = entry.clone() {
            // `.stage-panel-hallInfo` and `.stage-panel-hallStats`: 15 px Arial on 25 px lines in the Winner's Circle's
            // yellow, the labels white (hall.js `showSelected`).
            let yellow = winner_color(out.art);
            let (font, lh) = (FontKind::ArialPx(15, false), 25.0);
            for (i, line) in [e.name.clone(), ctx.catalog.truck_name(&e.truck), skill(ctx, e.difficulty)].iter().enumerate() {
                ui.text_shadowed(font, 62.0, 137.0 + i as f32 * lh, line, yellow, HARD_SHADOW);
            }
            winner_stat(ui, font, [227.0, 137.0], &ctx.tr("Points"), &(e.points as i64).to_string(), yellow);
            let fl = if e.fastest_lap > 0.0 { time(e.fastest_lap) } else { String::new() };
            winner_stat(ui, font, [227.0, 137.0 + lh], &ctx.tr("Fast Lap"), &fl, yellow);
            let t = if e.time > 0.0 { time(e.time) } else { String::new() };
            winner_stat(ui, font, [227.0, 137.0 + 2.0 * lh], &ctx.tr("Time"), &t, yellow);
            if !e.truck.is_empty() {
                ctx.preview = Some(PreviewRequest { truck: e.truck.clone(), rect: if out.art { [397.0, 74.0, 194.0, 145.0] } else { [398.0, 75.0, 194.0, 146.0] }, mode: "crown", control: Default::default() });
            }
            // A saved race of the human-driven truck can be watched again (OMC only): press Enter, double-click the
            // row, or click Replay. Race runs a live race against it as a ghost.
            let info = replay_id.as_deref().and_then(|id| ctx.data.hall_replay_info(id)).copied();
            // The main race settings a ghost race loads, shown before the player clicks Race (OMC only): the laps,
            // the weather from the replay header, and the physics from its conditions block.
            let mut settings = vec![(ctx.tr("Laps"), e.ghost_race_laps().to_string())];
            if let Some(info) = info {
                settings.push((ctx.tr("Weather"), ctx.tr(&weather_name(info.weather as i32))));
                let physics = info.physics.unwrap_or_else(|| {
                    let game = ctx.catalog.track(&e.track).map(|t| t.game.as_str());
                    // Older replays without conditions run on the player's settings for their chosen truck.
                    let player = ctx.player_truck().unwrap_or_else(|| e.truck.clone());
                    resolve_physics(ctx.data.settings.physics, Some(&player), game)
                });
                settings.push((ctx.tr("Physics"), ctx.tr(physics_model(physics.as_str()).label)));
            }
            let sfont = FontKind::ArialPx(12, false);
            let mut sx = 62.0;
            for (label, value) in &settings {
                let text = format!("{label}: ");
                let w = ui.text_width(sfont, &text).max(34.0);
                let value = ui.ellipsize(sfont, value, (388.0 - (sx + w)).max(18.0));
                ui.text_shadowed(sfont, sx, 209.0, &text, colors::WHITE, HARD_SHADOW);
                ui.text_shadowed(sfont, sx + w, 209.0, &value, yellow, HARD_SHADOW);
                sx += w + ui.text_width(sfont, &value) + 10.0;
            }
        }
        // Replay (a compact rectangular key) sits to the left of Ghost Race, both left of Continue on the bottom
        // row. The blank classic key art keeps their four states (normal, pressed, hover, disabled) in the classic
        // menus, and the modern bar style is the fallback otherwise.
        let can_run = replay_id.is_some();
        let race_rect = if out.art { [390.0, 410.0, 115.0, 40.0] } else { [390.0, 408.0, 115.0, 44.0] };
        let replay_rect = [302.0, 414.0, 80.0, 32.0];
        let (style, race_sheet, replay_sheet) = if out.art {
            (ButtonStyle::ClassicBlank { go: false }, ctx.art.ui_image("GOVALBTN"), ctx.art.ui_image("GNAVBTN"))
        } else {
            (ButtonStyle::Bar { current: false, go: false, primary: false }, None, None)
        };
        if ui.button_art("hall.replay", replay_rect, &ctx.tr("Replay"), style, can_run, "STARTOFF", replay_sheet.as_ref()) {
            play = true;
        }
        if ui.button_art("hall.race", race_rect, &ctx.tr("Ghost Race"), style, can_run, "STARTOFF", race_sheet.as_ref()) {
            race = true;
        }
        if let Some(id) = replay_id {
            if race {
                ctx.actions.push(MenuAction::HallRace(id));
            } else if play {
                ctx.actions.push(MenuAction::HallReplay(id));
            }
        }
        Nav::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::make;
    use crate::bitmap::context::HallReplayInfo;
    use crate::bitmap::menus::Route;
    use crate::bitmap::screens::net_kit::test_support::Harness;
    use omc_rules::catalog::CatalogTrack;
    use omc_rules::hall_of_fame::HallEntry;

    fn replay_info() -> HallReplayInfo {
        HallReplayInfo { weather: 0, physics: Some(omc_rules::settings::Physics::Cp4), difficulty: Some(1) }
    }

    fn entry(replay: Option<&str>) -> HallEntry {
        HallEntry {
            name: "Ann".into(), truck: "BIGFOOT.TRK".into(), track: "TPARK.SIT".into(), track_name: "Farm Road 29".into(),
            mode: "circuit".into(), difficulty: 1, laps: 1, points: 900.0, time: 60.0, fastest_lap: 20.0,
            date: "2026-12-18".into(), replay: replay.map(String::from),
        }
    }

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

    // Replay (compact rectangular key) sits left of Ghost Race on the Hall's bottom row, before Continue.
    const REPLAY_BTN: [f32; 2] = [342.0, 430.0];
    const RACE_BTN: [f32; 2] = [447.5, 430.0];

    #[test]
    fn an_entry_with_a_saved_replay_plays_it_and_one_without_does_not() {
        let mut h = Harness::new();
        h.catalog.tracks = vec![
            CatalogTrack { file: "TPARK.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() },
            CatalogTrack { file: "OTHER.SIT".into(), name: "Other Track".into(), race_type: "circuit".into(), ..Default::default() },
        ];
        h.data.hall.entries.push(entry(Some("abc-1")));
        h.data.hall_replays.insert("abc-1".into(), replay_info());
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Hall { track: Some("OTHER.SIT".into()), selected: None }, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        // Opening Hall on OTHER selects that board with no saved recordings: Ghost Race and Replay stay drawn, disabled.
        assert!(h.texts.iter().any(|t| t == "Ghost Race") && h.texts.iter().any(|t| t == "Replay"));
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert!(actions.is_empty());
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(REPLAY_BTN), "", vec![]);
        assert!(actions.is_empty());
        // The icon's route opens on TPARK's board, whose entry has a saved recording.
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Hall { track: Some("TPARK.SIT".into()), selected: None }, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert_eq!(actions, vec![MenuAction::HallRace("abc-1".into())]);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(REPLAY_BTN), "", vec![]);
        assert_eq!(actions, vec![MenuAction::HallReplay("abc-1".into())]);
        // Remove the saved replay file: the buttons are disabled and neither click asks for one.
        h.data.hall_replays.remove("abc-1");
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Ghost Race") && h.texts.iter().any(|t| t == "Replay"));
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert!(actions.is_empty());
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(REPLAY_BTN), "", vec![]);
        assert!(actions.is_empty());
        // Remove the link itself too.
        h.data.hall.entries[0].replay = None;
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(REPLAY_BTN), "", vec![]);
        assert!(actions.is_empty());
    }
}
