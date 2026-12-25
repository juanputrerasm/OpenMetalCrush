//! The Drag Weekend, ported from OpenMTM2 `src/ui/screens/drag-event.js` (the event's rules are
//! `omc_rules::drag_event`, hosted by `omc_rules::drag_weekend`), with `runPass` of `src/app/drag-weekend.js` and
//! `runEvent`'s drag strip and `takeDragWeekend` of `src/app/tournament.js`: qualifying, then the bracket, each
//! pairing driven, watched or simulated, then the final order. Drawn on the plain stage in both skins: the game has
//! no art for it.
//!
//! A pass is run as a race (`MenuAction::StartRace` with its `drag` pass); the app hands the race's rows back to the
//! weekend (`take_pass`) and comes back here.

use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext, RaceRequest};
use crate::bitmap::menus::{modal_box, Nav, Route};
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};
use omc_rules::drag_event::{can_simulate, choose_lane, current_pairing, final_order, simulate_others, simulate_pairing, win_odds, DragEvent, FieldEntry, How, Last, Outcome, Phase, Strip};
use omc_rules::drag_weekend::{next_pass, start_drag_weekend, DragWeekend, StartWeekend, LEFT, RIGHT};
use omc_rules::race_points::series_place_points;
use omc_rules::tournament::{drag_event_points, DragDriver};

/// Message tags.
const LANES: [&str; 2] = ["left", "right"];

/// `roundName` with the table in force: Final, Semi-final, Round of 8.
fn round(ctx: &MenuContext, event: &DragEvent, round: usize) -> String {
    match event.bracket.len() - round {
        1 => ctx.tr("Final"),
        2 => ctx.tr("Semi-final"),
        left => ctx.t("Round of <<1>>", &[&(1usize << left).to_string()]),
    }
}

fn seconds(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.2}")).unwrap_or_default()
}

/// The race type a pass is run as: a Parallel race (a track's .CPX) keeps its own, a drag strip runs a drag.
fn pass_mode(ctx: &MenuContext, strip: &str) -> Option<(String, String)> {
    let t = ctx.catalog.track(strip)?;
    let mode = if t.race_rules.as_deref() == Some("parallel") { t.race_type.clone() } else { "drag".to_string() };
    Some((t.key().to_string(), mode))
}

/// `runPass`: the weekend's next pass on the race screen. `lane` is the player's in qualifying.
pub fn run_pass(ctx: &mut MenuContext, lane: usize) {
    let Some(w) = ctx.data.drag_weekend.as_mut() else { return };
    let strip = w.event.strip.file.clone();
    let qualifying = w.event.phase == Phase::Qualifying;
    let pass = next_pass(w, lane);
    let (difficulty, weather, ai_speed, laps) = (w.difficulty, w.weather, w.ai_speed, w.laps);
    let Some((track, mode)) = pass_mode(ctx, &strip) else {
        ctx.actions.push(MenuAction::Alert(ctx.t("<<1>> is not installed.", &[&strip])));
        return;
    };
    let Some(first) = pass.entrants.first().cloned() else { return };
    let setup = first.player.then(|| ctx.data.profiles.current_driver().garage.clone());
    ctx.actions.push(MenuAction::StartRace(RaceRequest {
        track,
        mode,
        // Qualifying is one lap; bracket passes run the chosen laps (CP4 2.0.52.4, CP4_ENGINE_UPDATES.md 9.4).
        laps: if qualifying { 1 } else { laps },
        difficulty,
        opponents: Vec::new(),
        weather,
        free_roam: false,
        truck: first.file,
        setup,
        demo: false,
        spectator: false,
        tournament: false,
        ai_speed,
        drag: Some(pass),
        net: None,
        game_mode: String::new(),
    }));
}

/// A tournament's drag event (`runEvent`): a weekend of the tournament's drivers, kept until it is over.
pub fn begin_for_tournament(ctx: &mut MenuContext, strip: Strip, weather: Option<u32>, laps: u32) -> Result<(), String> {
    if ctx.data.drag_weekend.as_ref().is_some_and(|w| w.tournament) {
        return Ok(());
    }
    let Some(t) = ctx.data.tournament.clone() else { return Ok(()) };
    let trucks: Vec<String> = ctx.trucks_shown().iter().map(|t| t.file.clone()).collect();
    let me = t.run.drivers.first().ok_or_else(|| ctx.tr("The tournament has no drivers."))?;
    let names = ctx.data.settings.ai_names.clone();
    let field: Vec<FieldEntry> = t.run.drivers.iter().map(|d| FieldEntry { name: d.name.clone(), truck: d.truck.clone(), player: d.player, personality: None }).collect();
    let o = StartWeekend {
        strip,
        trucks: &trucks,
        player_truck: &me.truck,
        player_name: &me.name,
        size: t.run.drivers.len(),
        difficulty: t.difficulty,
        weather,
        ai_speed: t.ai_speed,
        laps: laps.max(1),
        ai_names: &names,
        field: Some(field),
        roster: None,
    };
    let mut w = start_drag_weekend(o, ctx.random)?;
    w.tournament = true;
    ctx.data.drag_weekend = Some(w);
    Ok(())
}

/// `takeDragWeekend`: the tournament's drag weekend is over, its points to the tournament and the weekend put away. A
/// series scores a drag round by the weekend's final order (classic on the 16-place table, championship on its own,
/// 16-truck drags on theirs); MTM1's tournaments keep MTM1's drag points.
fn take_drag_weekend(ctx: &mut MenuContext) {
    let (Some(t), Some(w)) = (ctx.data.tournament.as_mut(), ctx.data.drag_weekend.as_ref()) else { return };
    if !w.tournament || w.event.phase != Phase::Done {
        return;
    }
    let event = &w.event;
    let points: Vec<i64> = match t.run.scoring {
        Some(scoring @ (0 | 1)) => {
            let order = final_order(event);
            let drags16 = t.run.format == Some(1) || order.len() > 8;
            let mut points = vec![0i64; event.drivers.len()];
            for (k, &d) in order.iter().enumerate() {
                points[d] = series_place_points(k as u32 + 1, scoring, drags16) as i64;
            }
            points
        }
        _ => {
            let drivers: Vec<DragDriver> = event.drivers.iter().map(|d| DragDriver { qualify: d.qualify, seed: d.seed, out: d.out.map(|o| o as u32), best: d.best }).collect();
            drag_event_points(event.bracket.len() as u32, event.winner, &drivers).into_iter().map(i64::from).collect()
        }
    };
    let _ = t.run.record_event(&points);
    ctx.data.dirty.run = true;
    ctx.data.drag_weekend = None;
}

/// What the last pass, simulation or bye came to.
fn last_note(ctx: &MenuContext, event: &DragEvent) -> String {
    let name = |d: Option<usize>| d.map(|d| event.drivers[d].name.clone()).unwrap_or_default();
    let Some(last) = &event.last else {
        return if event.phase == Phase::Bracket { ctx.t("Qualifying is over. The baseline is <<1>> s.", &[&seconds(event.baseline)]) } else { String::new() };
    };
    let which = round(ctx, event, last.round);
    let again = match last.outcome {
        Outcome::DeadHeat => Some("a dead heat"),
        Outcome::DoubleDq => Some("both trucks were disqualified"),
        Outcome::Rerun => Some("a disqualified truck hit the other"),
        Outcome::NoResult => Some("neither truck set a time"),
        Outcome::Settled => None,
    };
    if let Some(again) = again {
        return ctx.t("<<1>>: <<2>>. The pairing is run again.", &[&which, &ctx.tr(again)]);
    }
    let Some(w) = last.winner else { return String::new() };
    let loser = last.drivers[1 - w];
    let how = if last.dq[1 - w] {
        ctx.t("<<1>> was disqualified", &[&name(loser)])
    } else if last.times[1 - w].is_none() {
        ctx.t("<<1>> set no time", &[&name(loser)])
    } else {
        ctx.t("<<1>> to <<2>>", &[&seconds(last.times[w]), &seconds(last.times[1 - w])])
    };
    let tag = if last.how == How::Simulated { "<<1>>: <<2>> beat <<3>> (simulated), <<4>>." } else { "<<1>>: <<2>> beat <<3>>, <<4>>." };
    ctx.t(tag, &[&which, &name(last.drivers[w]), &name(loser), &how])
}

/// What a pairing's odds were worked out for: its round, its pair and the last pass.
type OddsKey = (usize, usize, Option<Last>);

pub struct DragEventScreen {
    confirm: bool,
    /// The current pairing's odds, worked out once for it (`winOdds`).
    odds: Option<(OddsKey, Option<f64>)>,
}

impl DragEventScreen {
    pub fn new(_ctx: &mut MenuContext) -> DragEventScreen {
        DragEventScreen { confirm: false, odds: None }
    }

    fn odds(&mut self, ctx: &mut MenuContext, event: &DragEvent) -> Option<f64> {
        let p = current_pairing(event)?;
        let key = (p.round, p.pair, event.last.clone());
        if self.odds.as_ref().is_none_or(|(k, _)| *k != key) {
            self.odds = Some((key, win_odds(event, ctx.random, 400)));
        }
        self.odds.as_ref().and_then(|o| o.1)
    }

    /// The drivers in their order: seed, qualifying time, best pass, and where they stand. The player's row is lit.
    fn table(ui: &mut Ui, ctx: &MenuContext, w: &DragWeekend, r: [f32; 4]) {
        let event = &w.event;
        let cols = [24.0, 130.0, 150.0, 40.0, 56.0, 50.0];
        let heads = ["", "Driver", "Truck", "Seed", "Qualify", "Best", ""];
        let mut x = r[0] + 3.0;
        for (h, cw) in heads.iter().zip(cols.iter().chain([&0.0])) {
            let h = if h.is_empty() { String::new() } else { ctx.tr(h) };
            ui.text(FontKind::Small, x, r[1], &h.to_uppercase(), colors::GOLD);
            x += cw;
        }
        let order = final_order(event);
        let rows: Vec<Vec<String>> = order
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let d = &event.drivers[i];
                let standing = if Some(i) == event.winner { ctx.tr("Winner") } else { d.out.map(|o| ctx.t("Out: <<1>>", &[&round(ctx, event, o)])).unwrap_or_default() };
                vec![
                    (k + 1).to_string(),
                    d.name.clone(),
                    ctx.catalog.truck_name(&d.truck),
                    d.seed.map(|s| s.to_string()).unwrap_or_default(),
                    if d.qualify.is_none() { ctx.tr("no time") } else { seconds(d.qualify) },
                    seconds(d.best),
                    standing,
                ]
            })
            .collect();
        let lr = [r[0], r[1] + 13.0, r[2], r[3] - 13.0];
        ui.panel(lr);
        let me = order.iter().position(|&i| event.drivers[i].player);
        ui.list("drag.table", lr, &rows, &cols, me, true);
    }

    /// The bracket: a column a round, each pairing its two drivers with their seeds and times.
    fn bracket(ui: &mut Ui, ctx: &MenuContext, event: &DragEvent, r: [f32; 4]) {
        let now = current_pairing(event);
        let rounds = event.bracket.len();
        let gap = 6.0;
        let cw = (r[2] - gap * (rounds as f32 - 1.0)) / rounds as f32;
        let head = ui.line_height(FontKind::Small) + 4.0;
        // A line a driver, as tall as the first round leaves room for.
        let first = event.bracket.first().map_or(1, Vec::len).max(1) as f32;
        let lh = ((r[3] - head) / first - 4.0).div_euclid(2.0).min(ui.line_height(FontKind::Small) + 1.0);
        let pair_h = lh * 2.0 + 3.0;
        for (ri, entries) in event.bracket.iter().enumerate() {
            let x = r[0] + ri as f32 * (cw + gap);
            ui.text(FontKind::Small, x + 2.0, r[1], &round(ctx, event, ri).to_uppercase(), colors::GOLD);
            let top = r[1] + head;
            // The pairs spread down the column, a later round's between the two that feed it.
            let step = ((r[3] - head) / entries.len() as f32).max(pair_h);
            for (p, entry) in entries.iter().enumerate() {
                let y = top + p as f32 * step + (step - pair_h) / 2.0;
                let box_r = [x, y, cw, pair_h];
                ui.fill(box_r, [10, 14, 24, 200]);
                let current = now.as_ref().is_some_and(|n| n.round == ri && n.pair == p);
                ui.frame_rect(box_r, if current { [0xf2, 0xa5, 0x16, 255] } else { [160, 180, 230, 70] });
                for slot in 0..2 {
                    let driver = entry.drivers[slot];
                    let bye = entry.how == Some(How::Bye);
                    let label = match driver {
                        Some(d) => format!("{}. {}", event.drivers[d].seed.unwrap_or(0), event.drivers[d].name),
                        None if bye => ctx.tr("bye"),
                        None => String::new(),
                    };
                    let time = if bye { String::new() } else if entry.dq[slot] { "DQ".into() } else { seconds(entry.times[slot]) };
                    let won = entry.over && entry.winner == Some(slot);
                    let player = driver.is_some_and(|d| event.drivers[d].player);
                    let color = if won { colors::GOLD } else if player { colors::WHITE } else if driver.is_none() { colors::MUTED } else { colors::TEXT };
                    let ly = y + 2.0 + slot as f32 * lh;
                    let tw = if time.is_empty() { 0.0 } else { ui.text_width(FontKind::Small, &time) + 6.0 };
                    ui.text_in(FontKind::Small, [x + 2.0, ly, cw - 4.0 - tw, lh], &label, color, Align::Left);
                    if !time.is_empty() {
                        ui.text_in(FontKind::Small, [x + cw - tw - 2.0, ly, tw, lh], &time, color, Align::Right);
                    }
                }
            }
        }
    }
}

impl Screen for DragEventScreen {
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        std::mem::take(&mut self.confirm)
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        ui.blocked = self.confirm;
        let out = frame(ui, ctx, &FrameSpec { title: "Drag Weekend", bar: Bar::None, ..Default::default() });
        if out.back {
            return Nav::Back;
        }
        let p = [20.0, 62.0, 600.0, 404.0];
        ui.panel(p);
        let Some(w) = ctx.data.drag_weekend.clone() else {
            // A weekend lives for the session: after a restart there is none to show.
            ui.paragraph(FontKind::Body, [p[0] + 12.0, p[1] + 12.0, p[2] - 24.0, 40.0], &ctx.tr("No drag weekend is in progress. Start one from the Races screen, on a drag strip."), colors::TEXT);
            return Nav::Stay;
        };
        let event = &w.event;
        let name = |d: usize| event.drivers[d].name.clone();
        let (x, inner) = (p[0] + 10.0, p[2] - 20.0);
        let by = p[1] + p[3] - 32.0;
        let mut nav = Nav::Stay;
        let mut bx = x;
        let mut button = |ui: &mut Ui, key: &str, label: &str, primary: bool| {
            let bw = ui.text_width(FontKind::Body, label) + 24.0;
            let hit = ui.button_sound(key, [bx, by, bw, 24.0], label, if primary { ButtonStyle::Primary } else { ButtonStyle::Normal }, true, "STARTOFF");
            bx += bw + 6.0;
            hit
        };
        let head_r = [x, p[1] + 6.0, inner, 18.0];
        let note_r = [x, p[1] + 24.0, inner, 16.0];
        ui.text_in(FontKind::Small, note_r, &last_note(ctx, event), colors::MUTED, Align::Left);
        match event.phase {
            Phase::Qualifying => {
                ui.text_in(FontKind::PxBold(15), head_r, &ctx.t("<<1>>: qualifying, <<2>> drivers", &[&event.strip.name, &event.drivers.len().to_string()]), colors::GOLD, Align::Left);
                let mut y = p[1] + 50.0;
                y += ui.paragraph(FontKind::Body, [x, y, inner, 60.0], &ctx.tr("Run one pass alone, in the lane you like. Your elapsed time is your qualifying time, and the order is the seeding for the bracket."), colors::TEXT) + 8.0;
                ui.paragraph(FontKind::Body, [x, y, inner, 60.0], &ctx.tr("A computer truck runs beside you: its time is the weekend's baseline, which the computer drivers' own times come from."), colors::MUTED);
                if button(ui, "drag.qualify.left", &ctx.tr("Qualify: left lane"), true) {
                    run_pass(ctx, LEFT);
                }
                if button(ui, "drag.qualify.right", &ctx.tr("Qualify: right lane"), true) {
                    run_pass(ctx, RIGHT);
                }
                if button(ui, "drag.cancel", &ctx.tr("Cancel"), false) {
                    self.confirm = true;
                }
            }
            Phase::Done | Phase::Bracket => {
                let rounds_h = (event.size / 2) as f32 * (ui.line_height(FontKind::Small) * 2.0 + 6.0) + ui.line_height(FontKind::Small) + 4.0;
                let bracket_h = rounds_h.min(205.0);
                let table_top = p[1] + 44.0;
                let bracket_top = by - 8.0 - bracket_h;
                Self::table(ui, ctx, &w, [x, table_top, inner, bracket_top - 8.0 - table_top]);
                Self::bracket(ui, ctx, event, [x, bracket_top, inner, bracket_h]);
                if event.phase == Phase::Done {
                    ui.text_in(FontKind::PxBold(15), head_r, &ctx.t("<<1>>: <<2>> wins the drag weekend", &[&event.strip.name, &event.winner.map(name).unwrap_or_default()]), colors::GOLD, Align::Left);
                    // A tournament's drag event: its points go to the tournament, which shows what is next.
                    if w.tournament && ctx.data.tournament.is_some() {
                        if button(ui, "drag.continue", &ctx.tr("Continue tournament"), true) {
                            take_drag_weekend(ctx);
                            nav = Nav::Replace(Route::Tournament);
                        }
                    } else if button(ui, "drag.continue", &ctx.tr("Continue"), true) {
                        ctx.data.drag_weekend = None;
                        nav = Nav::Replace(Route::Races);
                    }
                } else if let Some(pairing) = current_pairing(event) {
                    let [a, b] = pairing.drivers;
                    let odds = self.odds(ctx, event);
                    let lanes = pairing.lanes.map(|l| format!(", {}", ctx.t("<<1>> in the <<2>> lane", &[&name(a), &ctx.tr(LANES[l[0]])]))).unwrap_or_default();
                    let odds = odds.map(|o| format!(" ({})", ctx.t("<<1>>% to <<2>>%", &[&(o * 100.0).round().to_string(), &((1.0 - o) * 100.0).round().to_string()]))).unwrap_or_default();
                    let against = ctx.t("<<1>> against <<2>>", &[&name(a), &name(b)]);
                    ui.text_in(FontKind::PxBold(15), head_r, &format!("{}: {}, {against}{lanes}{odds}", event.strip.name, round(ctx, event, pairing.round)), colors::GOLD, Align::Left);
                    // The better seed picks the lane: a player who has the choice makes it here.
                    match pairing.lanes {
                        Some(l) => {
                            let label = match pairing.drivers.iter().position(|&i| event.drivers[i].player) {
                                Some(slot) => ctx.t("Race (<<1>> lane)", &[&ctx.tr(LANES[l[slot]])]),
                                None => ctx.tr("Watch"),
                            };
                            if button(ui, "drag.race", &label, true) {
                                run_pass(ctx, LEFT);
                            }
                        }
                        None => {
                            for (lane, key, label) in [(LEFT, "drag.race.left", "Race: left lane"), (RIGHT, "drag.race.right", "Race: right lane")] {
                                if button(ui, key, &ctx.tr(label), true) {
                                    if let Some(w) = ctx.data.drag_weekend.as_mut() {
                                        choose_lane(&mut w.event, lane);
                                    }
                                    run_pass(ctx, LEFT);
                                }
                            }
                        }
                    }
                    if can_simulate(event) && button(ui, "drag.simulate", &ctx.tr("Simulate"), false) {
                        if let Some(w) = ctx.data.drag_weekend.as_mut() {
                            let _ = simulate_pairing(&mut w.event, ctx.random, None);
                        }
                    }
                    if button(ui, "drag.others", &ctx.tr("Run all others"), false) {
                        if let Some(w) = ctx.data.drag_weekend.as_mut() {
                            simulate_others(&mut w.event, ctx.random);
                        }
                    }
                    if button(ui, "drag.cancel", &ctx.tr("Cancel"), false) {
                        self.confirm = true;
                    }
                }
            }
        }
        ui.blocked = false;
        if self.confirm {
            match modal_box(ui, ctx.strings, &ctx.tr("Abandon the drag weekend?"), &["Cancel", "OK"]) {
                Some(1) => {
                    self.confirm = false;
                    // Abandoning a tournament's drag event abandons the tournament.
                    if ctx.data.drag_weekend.as_ref().is_some_and(|w| w.tournament) {
                        ctx.data.tournament = None;
                        ctx.data.dirty.run = true;
                    }
                    ctx.data.drag_weekend = None;
                    return Nav::Replace(Route::Races);
                }
                Some(_) => self.confirm = false,
                None => {}
            }
        }
        nav
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::NetView;
    use crate::bitmap::screens::net_kit::test_support::Harness;

    #[test]
    fn no_weekend_is_said_in_spanish() {
        let mut h = Harness::new();
        h.strings = omc_rules::strings::load_strings("es", Vec::new());
        let net = NetView::default();
        let mut screen = h.with(&net, DragEventScreen::new).0;
        h.frame(&mut screen, &net, None, "", Vec::new());
        assert!(h.texts.iter().any(|t| t == "FIN DE SEMANA DE ACELERACIÓN"), "{:?}", h.texts);
    }
}
