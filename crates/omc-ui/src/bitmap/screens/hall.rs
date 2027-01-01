//! The Hall of Fame, ported from OpenMTM2 `src/ui/screens/hall.js`: one track's board under the six columns printed
//! on the art, the picked entry's driver, truck and figures, and its truck crowned in the preview opening. The
//! tournaments that were finished are listed after the tracks.

use super::results::{short_time, winner_color, winner_stat};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext, PreviewRequest};
use crate::bitmap::draw::Image;
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, inside, Align, ButtonStyle, FontKind, Ui, HARD_SHADOW};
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
                    if e.fastest_lap > 0.0 { time(e.fastest_lap) } else { String::new() },
                    String::new(),
                ]
            })
            .collect();
        let entry = rows.get(self.selected).map(|e| (*e).clone());
        // The playable Hall recording of each row (its replay file is still in the Hall of Fame's replay store).
        let recording: Vec<Option<String>> = rows.iter().map(|e| e.replay.clone().filter(|id| ctx.data.has_hall_replay(id))).collect();
        let replay_id = recording.get(self.selected).cloned().flatten();
        let table = [29.0, 264.0, 582.0, 124.0];
        let heads = ["Place", "Player", "Truck", "Skill Level", "Points", "Time", "Fast Lap"];
        let widths = [56.0, 100.0, 120.0, 100.0, 58.0, 52.0, 64.0];
        if !out.art {
            ui.panel(table);
            let mut x = table[0] + 3.0;
            // `.stage-modern .hall-results th`: 9 px, bold, gold. Fast Lap leaves the right end for the row play icon.
            for (h, w) in heads.iter().zip(widths) {
                ui.text(FontKind::PxBold(9), x, table[1] - 12.0, &ctx.tr(h), colors::GOLD);
                x += w;
            }
        } else {
            // The art's header has no Fast Lap column: repaint its header bar to fit the extra column.
            let hdr = [table[0], table[1] - 18.0, table[2], 18.0];
            ui.fill(hdr, [54, 68, 82, 255]);
            ui.fill([hdr[0], hdr[1], hdr[2], 2.0], [104, 120, 134, 255]);
            ui.fill([hdr[0], hdr[1] + 2.0, hdr[2], 3.0], [78, 94, 108, 255]);
            ui.fill([hdr[0], hdr[1] + hdr[3] - 2.0, hdr[2], 2.0], [28, 38, 48, 255]);
            let mut x = table[0] + 4.0;
            for (h, w) in heads.iter().zip(widths) {
                ui.text_in_shadowed(FontKind::Button, [x, hdr[1], w - 6.0, hdr[3]], &ctx.tr(h), [244, 241, 232, 255], Align::Left, HARD_SHADOW);
                x += w;
            }
        }
        let reveal = std::mem::take(&mut self.reveal);
        let ev = if out.art {
            let mut icon = |k: usize| ctx.art.ui_image(&format!("RESULT{}", k + 1));
            ui.list_rows(FontKind::Px(12), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, Some(&mut icon), &[])
        } else {
            ui.list_rows(FontKind::Px(11), "hall.table", table, &cells, &widths, Some(self.selected), true, reveal, None, &[])
        };

        // A Play icon on each row to watch its replay, at the right end of the row after the time. It is part of the
        // scrolling rows, so it draws and hit-tests with the list's current top row; hover says what it does, and a
        // row without a saved recording shows it disabled. The bottom Race Ghost key handles racing the selected row.
        let row_h = if out.art { 25.0 } else { ui.line_height(FontKind::Px(11)) + 3.0 };
        let top = ui.list_scroll_top("hall.table");
        let visible = ((table[3] / row_h).floor() as usize).max(1);
        let drawn = if out.art { (table[3] / row_h).ceil() as usize } else { visible };
        let body_right = table[0] + table[2] - if out.art && rows.len() > visible { 10.0 } else { 0.0 };
        let pointer = ui.input.pointer.map(|p| ui.map.to_stage(p));
        let pressed = ui.input.pressed && !ui.shut();
        let mut icon_action: Option<MenuAction> = None;
        let mut tip: Option<([f32; 4], String)> = None;
        for (vis, k) in (top..rows.len()).take(drawn).enumerate() {
            let row_y = table[1] + vis as f32 * row_h;
            if row_y + row_h > table[1] + table[3] {
                break;
            }
            let icon_y = (row_y + (row_h - 10.0) / 2.0).round();
            let hit_y = (row_y + (row_h - 14.0) / 2.0).round();
            let play_draw = [body_right - 17.0, icon_y, 10.0, 10.0];
            let play_hit = [body_right - 19.0, hit_y, 14.0, 14.0];
            let id = recording.get(k).and_then(|r| r.as_deref());
            let selected_row = k == self.selected;
            let base = if selected_row { colors::WHITE } else if out.art { [16, 16, 18, 255] } else { colors::TEXT };
            let off = if out.art { [86, 86, 90, 255] } else { [0x70, 0x76, 0x80, 255] };
            let hot = if out.art { [0, 92, 196, 255] } else { colors::GOLD };
            let over = pointer.filter(|p| inside(table, *p));
            let play_hot = id.is_some() && over.is_some_and(|p| inside(play_hit, p));
            draw_play_icon(ui, play_draw, if id.is_none() { off } else if play_hot { hot } else { base });
            if let Some(p) = over {
                if inside(play_hit, p) {
                    tip = Some((play_hit, ctx.tr(if id.is_some() { "Watch this replay" } else { "No recording for this entry" })));
                }
            }
            if pressed && icon_action.is_none() {
                if let Some(p) = over {
                    if let Some(id) = id {
                        if inside(play_hit, p) {
                            icon_action = Some(MenuAction::HallReplay(id.to_string()));
                        }
                    }
                }
            }
        }
        if let Some((anchor, text)) = tip {
            draw_hall_tooltip(ui, anchor, &text);
        }

        let play = ev.activated.is_some() && icon_action.is_none();
        if icon_action.is_none() {
            if let Some(k) = ev.clicked.or(ev.activated) {
                self.selected = k;
            }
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
        // Race Ghost is the oval key like Continue, near it on the bottom row. The blank classic key art keeps its
        // four states (normal, pressed, hover, disabled) in the classic menus, and the modern bar style is the
        // fallback otherwise. Each row's Play icon is the only View Replay control.
        let can_run = replay_id.is_some();
        let key_y = if out.art { 410.0 } else { 408.0 };
        let key_h = if out.art { 40.0 } else { 44.0 };
        let race_rect = [388.0, key_y, 115.0, key_h];
        if out.art {
            let sheet = ctx.art.ui_image("HLFOVAL");
            if oval_key(ui, "hall.race", race_rect, &ctx.tr("Race Ghost"), can_run, sheet.as_ref()) {
                race = true;
            }
        } else if ui.button_art("hall.race", race_rect, &ctx.tr("Race Ghost"), ButtonStyle::Bar { current: false, go: false, primary: false }, can_run, "STARTOFF", None) {
            race = true;
        }
        if let Some(action) = icon_action {
            ctx.actions.push(action);
        } else if let Some(id) = replay_id {
            if race {
                ctx.actions.push(MenuAction::HallRace(id));
            } else if play {
                ctx.actions.push(MenuAction::HallReplay(id));
            }
        }
        Nav::Stay
    }
}

/// A four-state oval blank key with its label drawn over it (normal, pressed, hover, disabled). The `HLFOVAL`
/// sheet is the high-resolution classic blank oval shipped with the menus.
fn oval_key(ui: &mut Ui, key: &str, rect: [f32; 4], label: &str, enabled: bool, sheet: Option<&Image>) -> bool {
    let hover = enabled && ui.hovered(rect);
    let pressed = ui.button_art(key, rect, label, ButtonStyle::Hotspot, enabled, "STARTOFF", None);
    let down = enabled && hover && ui.input.down;
    let (frame, color) = if !enabled {
        (3, [76, 76, 80, 255])
    } else if pressed || down {
        (1, [0, 0, 255, 255])
    } else if hover {
        (2, [0, 0, 255, 255])
    } else {
        (0, [16, 16, 18, 255])
    };
    if let Some(img) = sheet {
        let fh = img.height as f32 / 4.0;
        ui.image(img, [0.0, frame as f32 * fh, img.width as f32, fh], rect, true);
    } else {
        let (top, bottom, edge) = if !enabled {
            ([92, 96, 100, 255], [62, 66, 70, 255], [70, 74, 78, 255])
        } else if pressed || down {
            ([196, 204, 214, 255], [118, 128, 140, 255], [90, 240, 110, 255])
        } else if hover {
            ([176, 184, 194, 255], [104, 114, 126, 255], [226, 232, 240, 255])
        } else {
            ([150, 156, 164, 255], [88, 94, 102, 255], [208, 212, 218, 255])
        };
        ui.round_box(rect, 5.0, 1.0, top, bottom, edge, Some([255, 255, 255, 54]));
    }
    ui.text_in(FontKind::Button, rect, label, color, Align::Centre);
    pressed
}

/// A small right-pointing triangle for a Hall of Fame row's View Replay icon, in a 10 x 10 pixel box.
fn draw_play_icon(ui: &mut Ui, r: [f32; 4], color: [u8; 4]) {
    const PLAY: [&str; 10] = [
        "##........",
        "####......",
        "######....",
        "########..",
        "##########",
        "##########",
        "########..",
        "######....",
        "####......",
        "##........",
    ];
    draw_pixels(ui, r, &PLAY, color);
}

fn draw_pixels(ui: &mut Ui, r: [f32; 4], rows: &[&str], color: [u8; 4]) {
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch == '#' {
                ui.fill([r[0] + x as f32, r[1] + y as f32, 1.0, 1.0], color);
            }
        }
    }
}

fn draw_hall_tooltip(ui: &mut Ui, anchor: [f32; 4], text: &str) {
    let font = FontKind::ArialPx(9, true);
    let w = ui.text_width(font, text) + 12.0;
    let h = ui.line_height(font) + 6.0;
    let x = (anchor[0] + anchor[2] / 2.0 - w / 2.0).clamp(2.0, 638.0 - w);
    let y = (anchor[1] - h - 3.0).max(2.0);
    ui.round_box([x, y, w, h], 3.0, 1.0, [16, 14, 12, 245], [10, 9, 8, 250], colors::GOLD, None);
    ui.text_in(font, [x, y, w, h], text, [255, 246, 222, 255], Align::Centre);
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

    fn hover(screen: &mut dyn Screen, h: &mut Harness, net: &NetView, at: [f32; 2]) {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Fonts, Input, Skin, StageMap, Ui};
        let fonts = Fonts::default();
        let mut out = DrawList::default();
        let mut state = std::mem::take(&mut h.state);
        h.now += 16.0;
        let input = Input { pointer: Some(at), now_ms: h.now, ..Default::default() };
        h.with(net, |ctx| {
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Modern);
            screen.ui(&mut ui, ctx);
            ui.finish();
        });
        h.state = state;
        h.texts = out.texts;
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

    // Race Ghost sits just left of Continue on the Hall's bottom row.
    const RACE_BTN: [f32; 2] = [445.5, 430.0];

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
        // Opening Hall on OTHER selects that board with no saved recordings: Race Ghost stays drawn, disabled.
        assert!(h.texts.iter().any(|t| t == "Race Ghost"));
        assert!(!h.texts.iter().any(|t| t == "View Replay"));
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert!(actions.is_empty());
        // The icon's route opens on TPARK's board, whose entry has a saved recording.
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Hall { track: Some("TPARK.SIT".into()), selected: None }, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert_eq!(actions, vec![MenuAction::HallRace("abc-1".into())]);
        // Remove the saved replay file: Race Ghost is disabled and no click asks for a race.
        h.data.hall_replays.remove("abc-1");
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        assert!(h.texts.iter().any(|t| t == "Race Ghost"));
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert!(actions.is_empty());
        // Remove the link itself too.
        h.data.hall.entries[0].replay = None;
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some(RACE_BTN), "", vec![]);
        assert!(actions.is_empty());
    }

    #[test]
    fn row_play_icon_acts_on_its_row_and_explains_itself_on_hover() {
        let mut h = Harness::new();
        h.catalog.tracks = vec![CatalogTrack { file: "TPARK.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() }];
        h.data.hall.entries.push(entry(Some("abc-1")));
        let mut second = entry(None);
        second.name = "Bob".into();
        h.data.hall.entries.push(second);
        h.data.hall_replays.insert("abc-1".into(), replay_info());
        let net = NetView::default();
        let (mut screen, _) = h.with(&net, |ctx| make(&Route::Hall { track: Some("TPARK.SIT".into()), selected: None }, ctx));
        h.frame(screen.as_mut(), &net, None, "", vec![]);
        // Row 0 has the recording: its play icon explains its action on hover.
        hover(screen.as_mut(), &mut h, &net, [599.0, 272.0]);
        assert!(h.texts.iter().any(|t| t == "Watch this replay"), "{:?}", h.texts);
        assert!(!h.texts.iter().any(|t| t == "Race this ghost"));
        // Clicking the row play icon launches that row's replay.
        let (_, actions) = h.frame(screen.as_mut(), &net, Some([599.0, 272.0]), "", vec![]);
        assert_eq!(actions, vec![MenuAction::HallReplay("abc-1".into())]);
        // Row 1 has no recording: its play icon is disabled and says so.
        hover(screen.as_mut(), &mut h, &net, [599.0, 287.0]);
        assert!(h.texts.iter().any(|t| t == "No recording for this entry"), "{:?}", h.texts);
        let (_, actions) = h.frame(screen.as_mut(), &net, Some([599.0, 287.0]), "", vec![]);
        assert!(actions.is_empty());
    }
}
