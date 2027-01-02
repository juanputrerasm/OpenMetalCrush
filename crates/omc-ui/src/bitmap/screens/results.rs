//! The Winner's Circle, ported from OpenMTM2 `src/ui/screens/results.js`: each truck's place, name, truck, skill,
//! points, time and best lap under the headings RESULTS.BMP paints, the first two in their frames (the player's own
//! lit, RESWIN1 or RESWIN2), the place icons (`RESULT<n>`). Counting the race for the driver, its points, the Hall of
//! Fame place and a tournament's event happen once, when the race hands its rows over (`take_results`).
//!
//! The winner turns crowned on the globe; the second place stands in the garage, drawn once (`createPreviewSlot`).

use super::Screen;
use crate::bitmap::context::{GameData, HallFocus, MenuContext, PreviewRequest, RaceResults};
use crate::bitmap::menus::Nav;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, Align, FontKind, Ui, HARD_SHADOW};
use omc_rules::catalog::Catalog;
use omc_rules::hall_of_fame::{add_entry, replay_id, HallEntry};
use omc_rules::profile::record_race;
use omc_rules::race_points::{race_points, series_place_points, PointsRow};
use omc_rules::race_setup::ordinal;
use omc_rules::winners::{crowd_cheers, winner_cells, ResultRow};

/// The points of each row (in finishing order): a Rumble's score, else the place's base with the lap bonuses.
pub fn points_of(rows: &[ResultRow], laps: u32, summit: bool) -> Vec<u32> {
    let mut order: Vec<&ResultRow> = rows.iter().collect();
    order.sort_by_key(|r| r.place);
    let list = race_points(&order.iter().map(|r| PointsRow { place: r.place, best: r.best, led: Some(r.led) }).collect::<Vec<_>>(), laps);
    rows.iter()
        .map(|r| {
            if r.left {
                0
            } else if summit {
                r.score.round().max(0.0) as u32
            } else {
                order.iter().position(|o| std::ptr::eq(*o, r)).map(|i| list[i]).unwrap_or(0)
            }
        })
        .collect()
}

/// What taking a race's results gave: the Winner's Circle's note, the Hall of Fame board and row the race took, and
/// the Hall of Fame entry added (with its replay key when it was given one).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakenResults {
    pub note: Option<String>,
    pub hall: Option<HallFocus>,
    pub entry: Option<HallEntry>,
}
/// The race was run: counted for the driver, a tournament's event recorded, a Hall of Fame place taken. Run once per
/// race; returns the note the screen shows ("Hall of Fame: 2nd on Farm Road 29.") and the place it highlights.
pub fn take_results(data: &mut GameData, catalog: &Catalog, results: &RaceResults, today: &str) -> TakenResults {
    take_results_with(data, catalog, results, today, false)
}

/// `take_results`, and (`save_replay`) the Hall of Fame entry added with a key for its saved replay of the
/// human-driven truck, when the result took a place. The caller writes the replay file under that key.
pub fn take_results_with(data: &mut GameData, catalog: &Catalog, results: &RaceResults, today: &str, save_replay: bool) -> TakenResults {
    let req = &results.request;
    let summit = req.mode == "summit";
    // An extension race shows its score as the points, and takes no Hall of Fame place (results.js).
    let extension = !req.game_mode.is_empty();
    let me = results.rows.iter().find(|r| r.player);
    let points = points_of(&results.rows, req.laps, summit || extension);
    if let Some(me) = me.filter(|m| !m.left) {
        record_race(data.profiles.current_driver_mut(), me.place);
        data.dirty.profiles = true;
    }
    // A tournament's race (`takeRace`): its points to the tournament, the player first, then the field's order.
    if req.tournament {
        if let Some(t) = data.tournament.as_mut() {
            if t.run.current_event().is_some() {
                // A Rumble scores by place whatever the scoring, never by its own points (CP4_EXE_ANALYSIS.md 25.3).
                let championship = t.run.scoring == Some(1);
                let scored: Vec<i64> = if championship || summit { results.rows.iter().map(|r| series_place_points(r.place, championship as u8, false) as i64).collect() } else { points.iter().map(|&p| p as i64).collect() };
                let n = t.run.drivers.len();
                let _ = t.run.record_event(&(0..n).map(|i| scored.get(i).copied().unwrap_or(0)).collect::<Vec<_>>());
                data.dirty.run = true;
            }
        }
    }
    let mut out = TakenResults::default();
    // Nor does one driven with an imported mutator on, and the screen says so.
    let mutated = !results.mutators.is_empty();
    if mutated && !extension {
        out.note = Some(note_part("Raced with <<1>>: not entered in the Hall of Fame.", &[&results.mutators.join(", ")]));
    }
    if let Some(me) = me.filter(|m| !m.left && !req.demo && !req.spectator && !extension && !mutated && (summit || (m.finished && !m.dq && m.race_time > 0.0))) {
        let track = catalog.track(&req.track);
        let i = results.rows.iter().position(|r| std::ptr::eq(r, me)).unwrap_or(0);
        let mut entry = HallEntry {
            name: data.profiles.current_driver().name.clone(),
            truck: req.truck.clone(),
            track: req.track.clone(),
            track_name: track.map(|t| t.name.clone()).unwrap_or_default(),
            mode: req.mode.clone(),
            difficulty: req.difficulty as i32,
            laps: req.laps as i32,
            points: points.get(i).copied().unwrap_or(0) as f64,
            time: if summit { req.laps as f64 * 60.0 } else { me.race_time },
            fastest_lap: me.best,
            date: today.to_string(),
            replay: None,
        };
        if save_replay {
            entry.replay = Some(replay_id(&entry, &data.hall));
        }
        if let Some(rank) = add_entry(&mut data.hall, entry.clone()) {
            data.dirty.hall = true;
            out.note = Some(note_part("Hall of Fame: <<1>> on <<2>>.", &[&ordinal(rank as u32), track.map(|t| t.name.as_str()).unwrap_or("")]));
            out.hall = Some(HallFocus { track: req.track.clone(), selected: rank - 1 });
            out.entry = Some(entry);
        }
    }
    if let Some(l) = results.rows.iter().find(|r| r.lost_on_penalties) {
        let line = note_part("<<1>> loses on penalties.", &[&l.name]);
        out.note = Some(out.note.map(|n| format!("{n}{NOTE_PARTS}{line}")).unwrap_or(line));
    }
    out
}

/// The note is kept as its messages' tags and arguments, worded when the screen draws it (`context.t`), so a language
/// changed afterwards words it too: parts apart by `NOTE_PARTS`, a part's tag and arguments by `NOTE_ARGS`.
const NOTE_PARTS: char = '\u{1e}';
const NOTE_ARGS: char = '\u{1f}';

fn note_part(tag: &str, args: &[&str]) -> String {
    std::iter::once(tag).chain(args.iter().copied()).collect::<Vec<_>>().join(&NOTE_ARGS.to_string())
}

/// The note in the table in force: "Hall of Fame: 2nd on Farm Road 29." (the place worded too, as results.js
/// `context.t(ordinal(rank))`).
pub fn note_text(note: &str, ctx: &MenuContext) -> String {
    note.split(NOTE_PARTS)
        .map(|part| {
            let mut it = part.split(NOTE_ARGS);
            let tag = it.next().unwrap_or("");
            let args: Vec<String> = it.enumerate().map(|(i, a)| if i == 0 && tag.starts_with("Hall of Fame") { ctx.tr(a) } else { a.to_string() }).collect();
            ctx.t(tag, &args.iter().map(String::as_str).collect::<Vec<_>>())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct Results {
    cheered: bool,
    reveal_player: bool,
}

impl Results {
    pub fn new(ctx: &mut MenuContext) -> Results {
        let me = ctx.results.and_then(|r| r.rows.iter().find(|x| x.player));
        let summit = ctx.results.is_some_and(|r| r.request.mode == "summit");
        // The crowd cheers while the player's win is shown (0x519212).
        let cheered = crowd_cheers(me, summit) && !ctx.data.settings.sound.muted;
        Results { cheered, reveal_player: true }
    }
}

impl Screen for Results {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        // CROWD.WAV looping on its KLP until the screen closes.
        if self.cheered {
            ctx.looped = Some("CROWD");
        }
        let Some(res) = ctx.results.cloned() else { return Nav::Replace(crate::bitmap::menus::Route::Races) };
        let req = &res.request;
        let summit = req.mode == "summit";
        let extension = !req.game_mode.is_empty();
        let bar = if req.tournament && ctx.data.tournament.is_some() { Bar::Tournament } else { Bar::Results };
        // Tags: the frame words the title and the labels.
        let labels = [("First", [24.0, 62.0, 140.0, 16.0]), ("Second", [328.0, 62.0, 140.0, 16.0])];
        let out = frame(ui, ctx, &FrameSpec { title: "Winner's Circle", backdrop: Some("RESULTS"), bar, labels: &labels, ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let mut sorted: Vec<&ResultRow> = res.rows.iter().collect();
        sorted.sort_by_key(|r| r.place);
        let points = points_of(&res.rows, req.laps, summit || extension);
        let pts = |r: &ResultRow| res.rows.iter().position(|x| std::ptr::eq(x, r)).and_then(|i| points.get(i).copied());
        let me = res.rows.iter().find(|r| r.player);
        if out.art {
            let lit = if me.is_some_and(|m| m.place == 2) { "RESWIN2" } else { "RESWIN1" };
            if let Some(img) = ctx.art.ui_image(lit) {
                // Under the previews, as the page lays the lit frame before them.
                ui.under = true;
                ui.picture(&img, [7.0, 78.0, 631.0, 187.0]);
                ui.under = false;
            }
        }
        // The first two: names, truck and skill, then points, lap and time.
        let (first_name, first_stats, second_name, second_stats, first_preview, second_preview) = if out.art {
            ([163.0, 92.0], [315.0, 92.0], [226.0, 185.0], [381.0, 185.0], [35.0, 96.0, 114.0, 85.0], [493.0, 157.0, 113.0, 85.0])
        } else {
            ([172.0, 80.0], [172.0, 134.0], [476.0, 80.0], [476.0, 134.0], [24.0, 80.0, 140.0, 106.0], [328.0, 80.0, 140.0, 106.0])
        };
        // `.stage-panel-firstName` and the others: 15 px Arial on 25 px lines in yellow over the art, 13 px on 18 px
        // lines on the modern stage; `.winner-label` white, at least 46 px wide.
        let (font, lh) = if out.art { (FontKind::ArialPx(15, false), 25.0) } else { (FontKind::ArialPx(13, false), 18.0) };
        let yellow = winner_color(out.art);
        let displayed_cells = |r: &ResultRow| {
            let mut cells = winner_cells(r, summit, extension, req.laps, req.difficulty as i32, pts(r));
            if out.art {
                for i in [5, 6] { cells[i] = short_time(&cells[i]).to_owned(); }
            }
            cells
        };
        for (row, name_at, stats_at) in [(sorted.first(), first_name, first_stats), (sorted.get(1), second_name, second_stats)] {
            let Some(r) = row else { continue };
            let c = displayed_cells(r);
            for (i, l) in [r.name.clone(), r.truck_name.clone(), ctx.tr(&c[3])].iter().enumerate() {
                ui.text_shadowed(font, name_at[0], name_at[1] + i as f32 * lh, l, yellow, HARD_SHADOW);
            }
            let p = if c[4].is_empty() { pts(r).unwrap_or(0).to_string() } else { c[4].clone() };
            let lap = if c[6].is_empty() { "-".to_string() } else { c[6].clone() };
            let time = if c[5].is_empty() { "-".to_string() } else { ctx.tr(&c[5]) };
            for (i, (label, value)) in [("Points", p), ("Lap", lap), ("Time", time)].iter().enumerate() {
                winner_stat(ui, font, [stats_at[0], stats_at[1] + i as f32 * lh], &ctx.tr(label), value, yellow);
            }
        }
        // First place crowned on the globe, second standing in the garage, drawn once (`createPreviewSlot`).
        if let Some(r) = sorted.first().filter(|r| !r.file.is_empty()) {
            ctx.preview = Some(PreviewRequest { truck: r.file.clone(), rect: first_preview, mode: "crown", control: Default::default() });
        }
        if let Some(r) = sorted.get(1).filter(|r| !r.file.is_empty()) {
            ctx.preview_second = Some(PreviewRequest { truck: r.file.clone(), rect: second_preview, mode: "still", control: Default::default() });
        }
        // The table.
        let mut table: [f32; 4] = if out.art { [32.0, 287.0, 572.0, 95.0] } else { [24.0, 214.0, 592.0, 184.0] };
        // On the modern stage the table reaches down to the buttons: what goes under it (a mode's breakdown, the Hall
        // of Fame note) is made room for by a shorter table, or it would lie over the buttons (user report).
        if !out.art {
            let detail = res.rows.iter().find(|r| r.player).map_or(0, |m| m.detail.len());
            let cols = (((table[2] + 10.0) / 180.0).floor() as usize).max(1);
            let mut under = 0.0;
            if detail > 0 {
                under += 4.0 + detail.div_ceil(cols) as f32 * ui.line_height(FontKind::Px(11)) + 2.0;
            }
            if res.note.is_some() {
                under += 2.0 + ui.line_height(FontKind::Small);
            }
            table[3] -= under;
        }
        if !out.art {
            ui.panel([table[0], table[1] - 14.0, table[2], table[3] + 14.0]);
            let mut x = table[0] + 3.0;
            // `.stage-modern .winners-table th`: 9 px, bold, gold.
            for (h, w) in ["Place", "Player Name", "Truck", "Skill Level", "Points", "Time", "Fast Lap"].iter().zip(COLS) {
                ui.text(FontKind::PxBold(9), x, table[1] - 12.0, &ctx.tr(h), colors::GOLD);
                x += w;
            }
        }
        let cells: Vec<Vec<String>> = sorted
            .iter()
            .map(|r| {
                let mut c = displayed_cells(r).to_vec();
                for i in [0, 3, 5] {
                    c[i] = ctx.tr(&c[i]);
                }
                if r.left {
                    c[1] = ctx.t("<<1>> (autopilot)", &[&c[1]]);
                }
                c
            })
            .collect();
        let player_row = sorted.iter().position(|r| r.player);
        if out.art {
            let mut icon = |k: usize| ctx.art.ui_image(&format!("RESULT{}", sorted[k].place));
            ui.list_rows(FontKind::Px(12), "results.table", table, &cells, &COLS[..6], player_row, true, self.reveal_player, Some(&mut icon), &[]);
            self.reveal_player = false;
        } else {
            ui.list_in(FontKind::Px(10), "results.table", table, &cells, &COLS[..6], player_row, true);
        }
        // A mode's breakdown of the player's score (Freestyle's categories), under the table (`.result-detail`: a grid
        // of 170 px columns at least, 10 px apart, 11 px, #f2c14e, 4 px below).
        let mut below = table[1] + table[3] + 2.0;
        if let Some(me) = res.rows.iter().find(|r| r.player).filter(|m| !m.detail.is_empty()) {
            let cols = (((table[2] + 10.0) / 180.0).floor() as usize).max(1);
            let width = (table[2] - 10.0 * (cols as f32 - 1.0)) / cols as f32;
            let lh = ui.line_height(FontKind::Px(11));
            let top = table[1] + table[3] + 4.0;
            for (i, line) in me.detail.iter().enumerate() {
                ui.text(FontKind::Px(11), table[0] + (i % cols) as f32 * (width + 10.0), top + (i / cols) as f32 * lh, line, DETAIL);
            }
            below = top + me.detail.len().div_ceil(cols) as f32 * lh + 2.0;
        }
        if let Some(n) = &res.note {
            if out.art {
                ui.text_in_shadowed(FontKind::PxBold(11), [table[0], below.max(389.0), table[2], 17.0], &note_text(n, ctx), colors::GOLD, Align::Left, HARD_SHADOW);
            } else {
                ui.text(FontKind::Small, table[0], below, &note_text(n, ctx), colors::GOLD);
            }
        }
        Nav::Stay
    }
}

/// `.result-detail`'s colour.
const DETAIL: [u8; 4] = [0xf2, 0xc1, 0x4e, 255];

/// The Winner's Circle's yellow (`.stage-panel-firstName`).
pub fn winner_color(art: bool) -> [u8; 4] {
    if art { [255, 255, 0, 255] } else { [0xf4, 0xe6, 0x6a, 255] }
}

pub fn short_time(value: &str) -> &str {
    match value.as_bytes() {
        [b'0', b'0'..=b'9', b':', ..] => &value[1..],
        _ => value,
    }
}

/// A `.winner-line` with its `.winner-label`: the label white, then the value in the yellow.
pub fn winner_stat(ui: &mut Ui, font: FontKind, at: [f32; 2], label: &str, value: &str, yellow: [u8; 4]) {
    let label = format!("{label}: ");
    let w = ui.text_width(font, &label).max(46.0);
    ui.text_shadowed(font, at[0], at[1], &label, colors::WHITE, HARD_SHADOW);
    ui.text_shadowed(font, at[0] + w, at[1], value, yellow, HARD_SHADOW);
}

/// The columns under the headings RESULTS.BMP paints.
const COLS: [f32; 7] = [47.0, 95.0, 146.0, 90.0, 57.0, 55.0, 70.0];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standings_trim_only_minute_padding() {
        assert_eq!(["00:21.50", "01:05.25", "10:05.25", "0/3", "DQ", ""].map(short_time),
            ["0:21.50", "1:05.25", "10:05.25", "0/3", "DQ", ""]);
    }

    #[test]
    fn points_follow_the_places() {
        let rows = vec![
            ResultRow { place: 2, best: 30.0, finished: true, ..Default::default() },
            ResultRow { place: 1, best: 29.0, led: 2, finished: true, player: true, ..Default::default() },
        ];
        assert_eq!(points_of(&rows, 2, false), [700, 900 + 100 + 100]);
        let summit = vec![ResultRow { place: 1, score: 31.6, ..Default::default() }];
        assert_eq!(points_of(&summit, 5, true), [32]);
    }
    #[test]
    fn a_fifth_place_opens_the_hall_on_its_row() {
        use crate::bitmap::screens::net_kit::test_support::data;
        let req = crate::bitmap::context::RaceRequest {
            track: "TPARK.SIT".into(), mode: "circuit".into(), laps: 1, difficulty: 1, opponents: Vec::new(), weather: Some(0),
            free_roam: false, truck: "BIGFOOT.TRK".into(), setup: None, demo: false, spectator: false, tournament: false,
            ai_speed: None, drag: None, net: None, game_mode: String::new(), ghost: None,
        };
        let results = RaceResults {
            request: req,
            rows: vec![ResultRow { place: 5, name: "Ann".into(), truck_name: "Bigfoot".into(), file: "BIGFOOT.TRK".into(), player: true, finished: true, race_time: 60.0, best: 30.0, ..Default::default() }],
            replay: false,
            note: None,
            hall: None,
            mutators: Vec::new(),
        };
        let catalog = Catalog::default();
        let mut d = data();
        for i in 0..4 {
            d.hall.entries.push(HallEntry {
                name: format!("A{i}"), truck: "BIGFOOT.TRK".into(), track: "TPARK.SIT".into(), track_name: "Farm Road 29".into(),
                mode: "circuit".into(), difficulty: 1, laps: 1, points: 0.0, time: 60.0, fastest_lap: 10.0 + i as f64,
                date: "2026-12-18".into(), replay: None,
            });
        }
        let taken = take_results(&mut d, &catalog, &results, "2026-12-18");
        assert_eq!(taken.hall, Some(HallFocus { track: "TPARK.SIT".into(), selected: 4 }));
        assert!(taken.note.is_some_and(|n| n.starts_with("Hall of Fame")));
        let entries = d.hall.entries.len();
        let taken = take_results(&mut d, &catalog, &RaceResults { mutators: vec!["MTM Drivetrain".into()], ..results }, "2026-12-18");
        assert_eq!((taken.hall, d.hall.entries.len()), (None, entries), "a race with a mutator on takes no place");
        assert!(taken.note.is_some_and(|n| n.starts_with("Raced with") && n.ends_with("MTM Drivetrain")));
    }

    #[test]
    fn a_hall_place_takes_a_replay_key_only_when_asked() {
        use crate::bitmap::screens::net_kit::test_support::data;
        let req = crate::bitmap::context::RaceRequest {
            track: "TPARK.SIT".into(), mode: "circuit".into(), laps: 1, difficulty: 1, opponents: Vec::new(), weather: Some(0),
            free_roam: false, truck: "BIGFOOT.TRK".into(), setup: None, demo: false, spectator: false, tournament: false,
            ai_speed: None, drag: None, net: None, game_mode: String::new(), ghost: None,
        };
        let results = RaceResults {
            request: req,
            rows: vec![ResultRow { place: 1, name: "Ann".into(), truck_name: "Bigfoot".into(), file: "BIGFOOT.TRK".into(), player: true, finished: true, race_time: 60.0, best: 20.0, ..Default::default() }],
            replay: true,
            note: None,
            hall: None,
            mutators: Vec::new(),
        };
        let catalog = Catalog::default();
        let mut off = data();
        let plain = take_results_with(&mut off, &catalog, &results, "2026-12-18", false);
        assert_eq!(plain.entry.unwrap().replay, None);
        let mut on = data();
        let saved = take_results_with(&mut on, &catalog, &results, "2026-12-18", true);
        let entry = saved.entry.unwrap();
        assert_eq!(entry.replay, Some(replay_id(&entry, &omc_rules::hall_of_fame::empty_hall())));
        assert_eq!(on.hall.entries.iter().filter(|e| e.replay == entry.replay).count(), 1);
        assert!(on.dirty.hall);
    }
}
