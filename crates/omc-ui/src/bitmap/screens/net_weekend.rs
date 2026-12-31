//! An online room's Drag Weekend, ported from OpenMTM2 `src/ui/screens/net-weekend.js` (the rules are
//! `omc_rules::net_weekend`, run by `openmetalcrush::net_weekend`): the drivers, the bracket, and what this player can do
//! now: get ready for the next pass, choose what to watch, or, for the room's owner, start the round and end the weekend.
//! Drawn on the plain stage, as the offline one.

use super::drag_event::{bracket_table, drivers_table, round, seconds, LANES};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext};
use crate::bitmap::menus::{modal_box, Nav, Route};
use crate::bitmap::net::NetRequest;
use crate::bitmap::stage::{frame, Bar, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};
use omc_rules::drag_event::Phase;
use omc_rules::net_weekend::{next_racers, open_pairings, picks_lane};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Leave,
    End,
}

pub struct NetWeekendScreen {
    ask: Option<Ask>,
}

impl NetWeekendScreen {
    pub fn new(ctx: &mut MenuContext) -> NetWeekendScreen {
        if ctx.net.game.is_some() {
            Self::net(ctx, NetRequest::WeekendReady { ready: false, lane: -1 });
        }
        NetWeekendScreen { ask: None }
    }

    fn net(ctx: &mut MenuContext, r: NetRequest) {
        ctx.actions.push(MenuAction::Net(r));
    }
}

impl Screen for NetWeekendScreen {
    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        self.ask.take().is_some()
    }

    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let Some(g) = ctx.net.game.clone() else { return Nav::Replace(Route::NetConnect) };
        let Some(v) = g.weekend.clone() else { return Nav::Replace(Route::Multiplayer) };
        let w = &v.weekend;
        let Some(event) = w.event.as_ref() else { return Nav::Replace(Route::Multiplayer) };
        ui.blocked = self.ask.is_some();
        let out = frame(ui, ctx, &FrameSpec { title: "Drag Weekend", bar: Bar::None, ..Default::default() });
        if out.back {
            // There is nowhere back to while the weekend runs: leaving the room is the way out.
            self.ask = Some(Ask::Leave);
        }
        let p = [20.0, 62.0, 600.0, 404.0];
        ui.panel(p);
        let me = w.driver_of(v.me);
        let mine = |i: usize| Some(i) == me;
        let name = |i: usize| event.drivers[i].name.clone();
        let (x, inner) = (p[0] + 10.0, p[2] - 20.0);
        let by = p[1] + p[3] - 32.0;
        let head_r = [x, p[1] + 6.0, inner, 18.0];
        let note_r = [x, p[1] + 24.0, inner, 16.0];
        let mut nav = Nav::Stay;
        let mut bx = x;
        let mut button = |ui: &mut Ui, key: &str, label: &str, primary: bool, on: bool| {
            let bw = ui.text_width(FontKind::Body, label) + 24.0;
            let hit = ui.button_sound(key, [bx, by, bw, 24.0], label, if primary { ButtonStyle::Primary } else { ButtonStyle::Normal }, on, "STARTOFF");
            bx += bw + 6.0;
            hit
        };
        if event.phase == Phase::Qualifying {
            let mut y = p[1] + 50.0;
            y += ui.paragraph(FontKind::Body, [x, y, inner, 60.0], &ctx.tr("Everybody runs one pass at the same time, alone, in the lane they like. The elapsed times are the seeding for the bracket."), colors::TEXT) + 8.0;
            if w.members.iter().any(Option::is_none) {
                y += ui.paragraph(FontKind::Body, [x, y, inner, 60.0], &ctx.tr("A computer truck runs beside you: its time is the weekend's baseline, which the computer drivers' own times come from."), colors::MUTED) + 8.0;
            }
            let lh = ui.line_height(FontKind::Body) + 4.0;
            for (i, d) in event.drivers.iter().enumerate() {
                let label = if d.player { d.name.clone() } else { format!("{} ({})", d.name, ctx.tr("Computer")) };
                let r = [x + (i / 8) as f32 * inner / 2.0, y + (i % 8) as f32 * lh, inner / 2.0 - 8.0, lh];
                ui.text_in(FontKind::Body, r, &label, if mine(i) { colors::WHITE } else { colors::TEXT }, Align::Left);
            }
        } else {
            let small = ui.line_height(FontKind::Small);
            let bracket_h = ((event.size / 2) as f32 * (small * 2.0 + 6.0) + small + 4.0).min(205.0);
            let (table_top, bracket_top) = (p[1] + 44.0, by - 8.0 - bracket_h);
            drivers_table(ui, ctx, event, &mine, [x, table_top, inner, bracket_top - 8.0 - table_top]);
            bracket_table(ui, ctx, event, &mine, None, [x, bracket_top, inner, bracket_h]);
        }
        let strip = &event.strip.name;
        let head = match event.phase {
            Phase::Done => ctx.t("<<1>>: <<2>> wins the drag weekend", &[strip, &event.winner.map(name).unwrap_or_default()]),
            Phase::Qualifying => ctx.t("<<1>>: qualifying, <<2>> drivers", &[strip, &event.drivers.len().to_string()]),
            Phase::Bracket => format!("{strip}: {}", round(ctx, event, event.round)),
        };
        ui.text_in(FontKind::PxBold(15), head_r, &head, colors::GOLD, Align::Left);
        if event.phase == Phase::Done {
            if button(ui, "nw.continue", &ctx.tr("Continue"), true, true) {
                if g.is_host {
                    Self::net(ctx, NetRequest::WeekendEnd);
                } else {
                    Self::net(ctx, NetRequest::WeekendSeen);
                    nav = Nav::Replace(Route::Multiplayer);
                }
            }
        } else if let Some(done) = &v.round {
            let seats = w.heat.as_ref().map(|h| h.seats.clone()).unwrap_or_default();
            let running: Vec<String> = seats.iter().enumerate().filter(|(k, _)| !done.contains(&(*k as u32 + 1))).map(|(_, &i)| name(i)).collect();
            if !running.is_empty() {
                ui.text_in(FontKind::Small, note_r, &ctx.t("On the strip: <<1>>", &[&running.join(", ")]), colors::MUTED, Align::Left);
            }
            if button(ui, "nw.leave", &ctx.tr("Disconnect"), false, true) {
                self.ask = Some(Ask::Leave);
            }
        } else {
            let open = open_pairings(w);
            let racing = me.is_some_and(|me| next_racers(w).contains(&me));
            let mut notes = Vec::new();
            if let Some((p, slot)) = me.and_then(|me| open.iter().find_map(|p| Some((p, p.drivers.iter().position(|&d| d == me)?)))) {
                notes.push(ctx.t("You race <<1>>.", &[&name(p.drivers[1 - slot])]));
                match p.lanes {
                    Some(l) => notes.push(ctx.t("Your lane: <<1>>.", &[&ctx.tr(LANES[l[slot].min(1)])])),
                    None if p.chooser != me => notes.push(ctx.tr("Your rival picks the lane.")),
                    None => {}
                }
            }
            if let Some(best) = me.and_then(|me| event.drivers[me].best) {
                notes.push(ctx.t("Your best pass: <<1>> s.", &[&seconds(Some(best))]));
            }
            if !v.waiting.is_empty() {
                notes.push(ctx.t("Not ready: <<1>>.", &[&v.waiting.join(", ")]));
            }
            ui.text_in(FontKind::Small, note_r, &notes.join(" "), colors::MUTED, Align::Left);
            // The owner's button starts the round; the others' says they are ready. Who picks a lane has one for each.
            let on = !g.is_host || v.waiting.is_empty();
            let labels = if g.is_host { ["Start: left lane", "Start: right lane", "Start the round"] } else { ["Ready: left lane", "Ready: right lane", "Ready"] };
            if !g.is_host && racing && g.ready {
                if button(ui, "nw.unready", &ctx.tr("Not Ready"), false, true) {
                    Self::net(ctx, NetRequest::WeekendReady { ready: false, lane: -1 });
                }
            } else if g.is_host || racing {
                let acts: &[(usize, i32, &str)] = if racing && picks_lane(w, v.me) { &[(0, 0, "nw.left"), (1, 1, "nw.right")] } else { &[(2, -1, "nw.go")] };
                for &(label, lane, key) in acts {
                    if button(ui, key, &ctx.tr(labels[label]), true, on) {
                        Self::net(ctx, if g.is_host { NetRequest::WeekendStart { lane } } else { NetRequest::WeekendReady { ready: true, lane } });
                    }
                }
            }
            if g.is_host && button(ui, "nw.end", &ctx.tr("End weekend"), false, true) {
                self.ask = Some(Ask::End);
            }
            if button(ui, "nw.leave", &ctx.tr("Disconnect"), false, true) {
                self.ask = Some(Ask::Leave);
            }
            // Who does not race picks what they watch.
            if !racing && !open.is_empty() {
                let mut options = vec![ctx.tr("Watch nothing")];
                options.extend(open.iter().map(|p| ctx.t("Watch <<1>> against <<2>>", &[&name(p.drivers[0]), &name(p.drivers[1])])));
                let mut at = v.watch.and_then(|w| open.iter().position(|p| p.pair == w)).map_or(0, |i| i + 1);
                if ui.select("nw.watch", [bx, by, (x + inner - bx).min(260.0), 24.0], &options, &mut at, true) {
                    Self::net(ctx, NetRequest::WeekendWatch(at.checked_sub(1).map(|i| open[i].pair)));
                }
            }
        }
        ui.blocked = false;
        if let Some(ask) = self.ask {
            // Out of the event, or its end seen: nothing is lost by leaving.
            if ask == Ask::Leave && (event.phase == Phase::Done || me.is_none()) {
                self.ask = None;
                Self::net(ctx, NetRequest::Disconnect);
                return Nav::Stay;
            }
            let text = if ask == Ask::Leave { "Leave the room? You are then out of the drag weekend." } else { "End the drag weekend for everyone?" };
            match modal_box(ui, ctx.strings, &ctx.tr(text), &["Cancel", "OK"]) {
                Some(1) => {
                    self.ask = None;
                    Self::net(ctx, if ask == Ask::Leave { NetRequest::Disconnect } else { NetRequest::WeekendEnd });
                }
                Some(_) => self.ask = None,
                None => {}
            }
        }
        nav
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::net::{LobbyView, NetView, WeekendView};
    use crate::bitmap::screens::net_kit::test_support::Harness;
    use omc_rules::drag_event::Strip;
    use omc_rules::net_weekend::{create_net_weekend, WeekendPlayer};

    fn net(host: bool, me: u32, waiting: Vec<String>) -> NetView {
        let players: Vec<WeekendPlayer> = [(1, "Ann"), (2, "Ben")].map(|(id, n)| WeekendPlayer { id, name: n.into(), truck: "A.TRK".into() }).into();
        let weekend = create_net_weekend(Strip { file: "D.SIT".into(), name: "The Strip".into() }, &players, 4, 1, &["X.TRK".into()], &["Bob".into()], &mut || 0.5).unwrap();
        let v = WeekendView { weekend, me, round: None, waiting, watch: None, follow: true };
        NetView { game: Some(LobbyView { rooms: true, is_host: host, laps: 1, can_weekend: true, weekend: Some(v), ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn a_player_is_unready_as_it_opens_and_the_owner_starts_the_round() {
        let mut h = Harness::new();
        let guest = net(false, 2, vec!["Ben".into()]);
        let (mut s, a) = h.with(&guest, NetWeekendScreen::new);
        assert_eq!(a, vec![MenuAction::Net(NetRequest::WeekendReady { ready: false, lane: -1 })]);
        h.frame(&mut s, &guest, None, "", vec![]);
        let has = |h: &Harness, t: &str| h.texts.iter().any(|x| x.contains(t));
        assert!(has(&h, "Ready: left lane") && has(&h, "Not ready: Ben.") && !has(&h, "End weekend"), "{:?}", h.texts);
        let owner = net(true, 1, vec![]);
        h.texts.clear();
        h.frame(&mut s, &owner, None, "", vec![]);
        assert!(has(&h, "Start: right lane") && has(&h, "End weekend"), "{:?}", h.texts);
        assert_eq!(h.frame(&mut s, &NetView::default(), None, "", vec![]).0, Nav::Replace(Route::NetConnect));
    }
}
