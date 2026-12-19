//! The Multiplayer Screen, ported from OpenMTM2 `src/ui/screens/multiplayer.js` (its `mount`: `showPlayers`,
//! `addLine`, `send`, `kickButton`, `muteButton`, the GO and Disconnect buttons; MONSTER_EXE_ANALYSIS.md 14.3, dialog
//! 7306): the players with their level, truck, latency and status, the messages, and a line to send one to everyone
//! or to one player. GO starts the race for the host; for the others it is Ready. The host picks the track, laps and
//! weather on the Races screen.
//!
//! Classic skin: the game's NETWORK.BMP, its lists and buttons where the art has them; the CB Radio (voice chat) is not
//! offered, so its button is painted over with the plain backdrop beside it, and a guest's GO is the art's Ready or Not
//! Ready button (READYBTN, NREDYBTN). An online room adds its code and invite link, and for its owner the computer
//! opponents; the owner (the host in a classic game) can remove a player.
//!
//! The session and its chat log are the app's (`NetView::game`); what the buttons do goes back as `NetRequest`s.

use super::net_kit::{field_entered, padlock, speaker};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext};
use crate::bitmap::draw::Image;
use crate::bitmap::menus::{modal_box, Nav, Route};
use crate::bitmap::nav::Rect;
use crate::bitmap::net::{LobbyView, NetRequest};
use crate::bitmap::stage::{frame, Bar, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};
use omc_rules::chat::{ChatLine, CHAT_MAX_CLASSIC};
use omc_rules::weather::WEATHER_NAMES;

/// The screen's regions (`regions` on the art, `modernRegions` on the plain stage).
struct Regions {
    players: Rect,
    info: Rect,
    connect: Rect,
    disconnect: Rect,
    messages: Rect,
    send_to: Rect,
    private: Rect,
    entry: Rect,
    send: Rect,
    go: Rect,
}

const CLASSIC: Regions = Regions {
    players: [33.0, 116.0, 573.0, 66.0],
    info: [380.0, 53.0, 226.0, 46.0],
    connect: [432.0, 192.0, 87.0, 20.0],
    disconnect: [520.0, 192.0, 87.0, 20.0],
    messages: [33.0, 236.0, 573.0, 94.0],
    send_to: [33.0, 372.0, 150.0, 20.0],
    private: [188.0, 373.0, 20.0, 20.0],
    entry: [211.0, 372.0, 334.0, 20.0],
    send: [551.0, 373.0, 55.0, 20.0],
    go: [508.0, 410.0, 115.0, 40.0],
};

const MODERN: Regions = Regions {
    players: [24.0, 64.0, 592.0, 120.0],
    info: [24.0, 190.0, 592.0, 40.0],
    connect: [400.0, 236.0, 100.0, 26.0],
    disconnect: [506.0, 236.0, 110.0, 26.0],
    messages: [24.0, 268.0, 592.0, 74.0],
    send_to: [24.0, 348.0, 150.0, 28.0],
    private: [178.0, 348.0, 28.0, 28.0],
    entry: [210.0, 348.0, 330.0, 28.0],
    send: [544.0, 348.0, 72.0, 28.0],
    go: [520.0, 408.0, 96.0, 44.0],
};

/// The CB Radio button on NETWORK.BMP (`radioCover`), painted over with the art 100 px to its right.
const RADIO_COVER: Rect = [30.0, 189.0, 96.0, 26.0];
/// The players' columns, shares of the width (`.net-players td:nth-child`).
const PLAYER_COLS: [f32; 5] = [0.21, 0.16, 0.27, 0.12, 0.24];
/// The chat pane keeps this many lines (app/net.js `LOG_LINES`; `while (body.rows.length > 60)`).
const KEPT_LINES: usize = 60;
const ROW_FONT: FontKind = FontKind::Px(11);
const NAME_COLOR: [u8; 4] = [0xf2, 0xc1, 0x4e, 255];
const NOTICE_COLOR: [u8; 4] = [0x9f, 0xb2, 0xff, 255];
const PRIVATE_COLOR: [u8; 4] = [0xff, 0xd0, 0xa0, 255];

pub struct Multiplayer {
    entry: String,
    /// Who the line goes to (`sendTo`): a player's id, or everyone.
    send_to: Option<u32>,
    priority: bool,
    /// The host asked to remove this player: `(dpid, name)` (`showConfirm`).
    kick: Option<(u32, String)>,
    /// The lists' scroll, rows from the top (players) and lines from the bottom (messages), and the info box's.
    players_top: f32,
    messages_up: f32,
    info_top: f32,
}

impl Multiplayer {
    pub fn new(ctx: &mut MenuContext) -> Multiplayer {
        // The host's track, laps and weather from the Races screen (`applyRaceConfig`).
        if ctx.net.game.is_some() {
            ctx.actions.push(MenuAction::Net(NetRequest::ApplyRaceConfig));
        }
        Multiplayer { entry: String::new(), send_to: None, priority: false, kick: None, players_top: 0.0, messages_up: 0.0, info_top: 0.0 }
    }

    fn net(ctx: &mut MenuContext, r: NetRequest) {
        ctx.actions.push(MenuAction::Net(r));
    }

    /// The pointer's place on the stage, and the wheel's lines when it is over `r`.
    fn wheel_over(ui: &Ui, r: Rect) -> f32 {
        let over = ui.input.pointer.map(|p| ui.map.to_stage(p)).is_some_and(|p| p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]);
        if over && !ui.blocked {
            ui.input.wheel
        } else {
            0.0
        }
    }

    /// `showPlayers`' table.
    fn players(&mut self, ui: &mut Ui, ctx: &mut MenuContext, g: &LobbyView, r: Rect, art: bool) {
        let row_h = ui.line_height(ROW_FONT) + 2.0;
        let widths: Vec<f32> = PLAYER_COLS.iter().map(|k| (r[2] * k).floor()).collect();
        let mut y = r[1];
        // The headings: the art has its own (screens.css hides the `thead` on it).
        if !art {
            let mut x = r[0];
            for (i, h) in ["Player", "Level", "Truck", "Latency", "Status"].iter().enumerate() {
                ui.text_in(FontKind::PxBold(11), [x + 4.0, y, widths[i] - 8.0, row_h + 2.0], &ctx.tr(h), colors::TEXT, Align::Left);
                x += widths[i];
            }
            y += row_h + 2.0;
            ui.fill([r[0], y - 1.0, r[2], 1.0], [0x2a, 0x32, 0x3a, 255]);
        }
        let visible = (((r[1] + r[3] - y) / row_h).floor() as usize).max(1);
        let max_top = g.players.len().saturating_sub(visible) as f32;
        self.players_top = (self.players_top + Self::wheel_over(ui, r)).clamp(0.0, max_top);
        let first = self.players_top.floor() as usize;
        for (k, p) in g.players.iter().enumerate().skip(first).take(visible) {
            let row = [r[0], y, r[2], row_h];
            if p.local {
                ui.fill(row, [41, 58, 146, 204]);
            }
            let mut x = r[0] + 4.0;
            let cell_end = r[0] + widths[0] - 4.0;
            if g.is_host && p.other_human() {
                let b = [x, y + 1.0, 12.0, row_h - 2.0];
                if ui.button(&format!("mp.kick.{k}"), b, "x", ButtonStyle::Normal, true) {
                    self.kick = Some((p.dpid, p.name.clone()));
                }
                x += 15.0;
            }
            if p.other_human() {
                let b = [x, y + 1.0, 14.0, row_h - 2.0];
                if ui.button(&format!("mp.mute.{k}"), b, "", ButtonStyle::Normal, true) {
                    Self::net(ctx, NetRequest::Mute { name: p.name.clone(), on: !p.muted });
                }
                let c = if p.muted { colors::WHITE } else { [255, 255, 255, 153] };
                speaker(ui, b[0] + 2.0, b[1] + (b[3] - 9.0) / 2.0, p.muted, c);
                x += 17.0;
            }
            let cells = [&p.level, &p.truck, &p.latency, &p.status];
            let ink = if art && !p.local { [0, 0, 0, 255] } else { colors::TEXT };
            ui.text_in(ROW_FONT, [x, y, (cell_end - x).max(0.0), row_h], &p.label, ink, Align::Left);
            let mut cx = r[0] + widths[0];
            for (i, c) in cells.iter().enumerate() {
                ui.text_in(ROW_FONT, [cx + 4.0, y, widths[i + 1] - 8.0, row_h], c, ink, Align::Left);
                cx += widths[i + 1];
            }
            y += row_h;
        }
    }

    /// `showPlayers`' game info: the room, the track, the laps and weather, the mode, the computers.
    fn info(&mut self, ui: &mut Ui, ctx: &mut MenuContext, g: &LobbyView, r: Rect) {
        // `.net-lobby .stage-panel-info`: black at 0.55, padding 3 px 6 px; 11 px on 1.4 lines with a shadow.
        ui.fill(r, [0, 0, 0, 140]);
        let inner = [r[0] + 6.0, r[1] + 3.0, r[2] - 12.0, r[3] - 6.0];
        let lh = if ui.skin_is_classic() { 13.0 } else { 11.0 * 1.4 };
        let mut lines = 1 + 1 + usize::from(g.room.is_some()) + usize::from(!g.mode.is_empty());
        let computers = g.rooms && !g.room.as_ref().is_some_and(|room| room.classic);
        lines += usize::from(computers);
        let max_top = (lines as f32 * lh - inner[3]).max(0.0);
        self.info_top = (self.info_top + Self::wheel_over(ui, r) * lh).clamp(0.0, max_top);
        let mut y = inner[1] - self.info_top;
        let fits = |y: f32| y >= inner[1] - 0.5 && y + lh <= inner[1] + inner[3] + 0.5;
        let bold = FontKind::PxBold(11);
        let clip = Some(inner);
        let text_y = |y: f32, ui: &Ui| (y + (lh - ui.line_height(ROW_FONT)) / 2.0).round();
        // One line: bold label, then the value.
        let strings = ctx.strings;
        let tr = |tag: &str| strings.tr(tag);
        let line = |ui: &mut Ui, y: f32, parts: &[(&str, bool)]| -> f32 {
            let mut x = inner[0];
            let ty = text_y(y, ui);
            for (t, b) in parts {
                let f = if *b { bold } else { ROW_FONT };
                x += ui.text_clipped(f, x, ty, t, colors::WHITE, clip);
            }
            x
        };
        if let Some(room) = &g.room {
            let mut x = line(ui, y, &[(&format!("{} ", tr("Room")), true), (&room.code, false)]);
            if room.locked && fits(y) {
                padlock(ui, x + 3.0, y + 3.0, colors::WHITE);
                x += 13.0;
            }
            if room.classic {
                x += ui.text_clipped(ROW_FONT, x, text_y(y, ui), &format!(" ({})", tr("Classic")), colors::WHITE, clip);
            }
            let copy = tr("Copy invite");
            let b = [x + 6.0, y + 1.0, ui.text_width(FontKind::Px(10), &copy) + 10.0, lh - 2.0];
            if fits(y) && ui.button("mp.invite", b, &copy, ButtonStyle::Normal, true) {
                Self::net(ctx, NetRequest::CopyInvite);
            }
            y += lh;
        }
        let track = g.track.clone().unwrap_or_else(|| tr(if g.is_host { "choose one on the Races screen" } else { "not chosen yet" }));
        line(ui, y, &[(&format!("{}: ", tr("Track")), true), (&track, false)]);
        y += lh;
        let weather = if g.weather < 0 { tr("Random") } else { WEATHER_NAMES.get(g.weather as usize).map(|w| tr(w)).unwrap_or_default() };
        // The app words the length label already (`t(... "Laps")`).
        let length = if g.length_label.is_empty() { tr("Laps") } else { g.length_label.clone() };
        line(ui, y, &[(&format!("{length}: "), true), (&format!("{}  ", g.laps), false), (&format!("{}: ", tr("Weather")), true), (&weather, false)]);
        y += lh;
        if !g.mode.is_empty() {
            line(ui, y, &[(&format!("{}: ", tr("Mode")), true), (&tr(&g.mode), false)]);
            y += lh;
        }
        if computers {
            if g.is_host {
                let x = line(ui, y, &[(&format!("{}: ", tr("Computers")), true)]);
                if fits(y) {
                    let options: Vec<String> = (0..8).map(|n: i32| n.to_string()).collect();
                    let mut at = g.computers.clamp(0, 7) as usize;
                    if ui.select("mp.computers", [x, y + 1.0, 36.0, lh - 2.0], &options, &mut at, true) {
                        Self::net(ctx, NetRequest::SetComputers(at as i32));
                    }
                }
            } else {
                line(ui, y, &[(&format!("{}: ", tr("Computers")), true), (&g.computers.to_string(), false)]);
            }
        }
    }

    /// `addLine`'s table: who sent each line and the line, the newest at the bottom.
    fn messages(&mut self, ui: &mut Ui, ctx: &mut MenuContext, g: &LobbyView, r: Rect, art: bool) {
        let lh = ui.line_height(ROW_FONT);
        let name_w = (r[2] * 0.27).floor();
        let mut top = r[1];
        if !art {
            ui.text_in(FontKind::PxBold(11), [r[0] + 4.0, top, name_w - 8.0, lh + 4.0], &ctx.tr("Received From"), colors::TEXT, Align::Left);
            ui.text_in(FontKind::PxBold(11), [r[0] + name_w + 4.0, top, r[2] - name_w - 8.0, lh + 4.0], &ctx.tr("Messages"), colors::TEXT, Align::Left);
            top += lh + 4.0;
            ui.fill([r[0], top - 1.0, r[2], 1.0], [0x2a, 0x32, 0x3a, 255]);
        }
        let area = [r[0], top, r[2], r[1] + r[3] - top];
        let lines: Vec<&ChatLine> = g.log.iter().rev().take(KEPT_LINES).collect::<Vec<_>>().into_iter().rev().collect();
        // Each row's wrapped text (`.net-messages td:last-child { white-space: normal }`).
        let rows: Vec<(String, Vec<String>, &ChatLine)> = lines
            .iter()
            .map(|l| {
                let who = if l.notice {
                    String::new()
                } else if l.private && !l.own {
                    format!("{} ({})", l.name, ctx.tr("private"))
                } else if l.team {
                    format!("{} ({})", l.name, ctx.tr("team"))
                } else {
                    l.name.clone()
                };
                (who, ui.wrap(ROW_FONT, &l.text, r[2] - name_w - 8.0), *l)
            })
            .collect();
        let badge = if art { ctx.art.ui_image("WARNICON") } else { None };
        let row_h = if art { (lh + 2.0).max(17.0) } else { lh + 2.0 };
        let total: f32 = rows.iter().map(|(_, t, _)| t.len().max(1) as f32 * row_h).sum();
        let max_up = (total - area[3]).max(0.0);
        self.messages_up = (self.messages_up - Self::wheel_over(ui, r) * row_h * 3.0).clamp(0.0, max_up);
        // Scrolled to the bottom (`scrollTo({ top: 1e6 })`), less what the wheel took back.
        let mut y = area[1] + area[3] - total + self.messages_up;
        for (who, text, l) in &rows {
            let h = text.len().max(1) as f32 * row_h;
            if y + h > area[1] && y < area[1] + area[3] {
                let clip = Some(area);
                let (name_c, text_c) = if art {
                    let ink = if l.priority { [176, 0, 0, 255] } else if l.private { [0, 0, 192, 255] } else { [0, 0, 0, 255] };
                    (ink, ink)
                } else if l.notice {
                    (NOTICE_COLOR, NOTICE_COLOR)
                } else if l.private {
                    (NAME_COLOR, PRIVATE_COLOR)
                } else {
                    (NAME_COLOR, colors::TEXT)
                };
                let icon = badge.as_ref().filter(|_| l.priority);
                if let Some(img) = icon {
                    // Clip the badge with its first line when scrolling wrapped messages.
                    let start = (area[1] - y).clamp(0.0, 16.0);
                    let end = (area[1] + area[3] - y).clamp(0.0, 16.0);
                    if end > start {
                        ui.image(img, [0.0, start, 16.0, end - start], [r[0] + name_w - 16.0, y + start, 16.0, end - start], false);
                    }
                }
                let who = ui.ellipsize(ROW_FONT, who, name_w - 8.0 - if icon.is_some() { 16.0 } else { 0.0 });
                let baseline = y + (row_h - lh) * 0.5;
                ui.text_clipped(ROW_FONT, r[0] + 4.0, baseline, &who, name_c, clip);
                for (i, t) in text.iter().enumerate() {
                    ui.text_clipped(ROW_FONT, r[0] + name_w + 4.0, baseline + i as f32 * row_h, t, text_c, clip);
                }
            }
            y += h;
        }
    }

    /// `send`: the line, recipient and priority are independent.
    fn send(&mut self, ctx: &mut MenuContext) {
        let text = self.entry.trim().to_string();
        if text.is_empty() {
            return;
        }
        let to = self.send_to;
        Self::net(ctx, NetRequest::Chat { text, to, priority: self.priority });
        self.entry.clear();
    }
}

fn priority_check(ui: &mut Ui, selected: &mut bool, sheet: Option<&Image>) {
    let sound = if *selected { "CHECKOFF" } else { "CHECKON" };
    let style = ButtonStyle::ToggleArt { selected: *selected };
    if ui.button_art("mp.private", CLASSIC.private, "", style, true, sound, sheet) {
        *selected = !*selected;
    }
}

impl Screen for Multiplayer {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        let Some(g) = ctx.net.game.clone() else { return Nav::Replace(Route::NetConnect) };
        let outer = ui.blocked;
        ui.blocked = outer || self.kick.is_some();
        let title = if g.name.is_empty() { "Multiplayer".to_string() } else { g.name.clone() };
        let out = frame(ui, ctx, &FrameSpec { title: &title, backdrop: Some("NETWORK"), bar: Bar::Net, current: Some(BarAction::Multi), ..Default::default() });
        if let Some(a) = out.action {
            ui.blocked = outer;
            return Nav::Bar(a);
        }
        let art = out.art;
        let rg = if art { &CLASSIC } else { &MODERN };
        // The art's CB Radio button, painted over with the plain backdrop beside it.
        if art {
            if let Some(img) = ctx.art.ui_image("NETWORK") {
                ui.image(&img, [RADIO_COVER[0] + 100.0, RADIO_COVER[1], RADIO_COVER[2], RADIO_COVER[3]], RADIO_COVER, false);
            }
        }
        self.players(ui, ctx, &g, rg.players, art);
        self.info(ui, ctx, &g, rg.info);
        // On the art its own Connect, Disconnect and Send buttons (transparent over them); Connect is never on.
        let plain = if art { ButtonStyle::Hotspot } else { ButtonStyle::Normal };
        let mut sheet = |name: &str| if art { ctx.art.ui_image(name) } else { None };
        let connect = sheet("CONBTN");
        let disconnect = sheet("DSCONBTN");
        let send = sheet("SENDBTN");
        if art {
            ui.button_art("mp.connect", rg.connect, "", plain, false, "STARTOFF", connect.as_ref());
        } else {
            ui.button("mp.connect", rg.connect, &ctx.tr("Connect"), ButtonStyle::Normal, false);
        }
        if ui.button_art("mp.disconnect", rg.disconnect, &if art { String::new() } else { ctx.tr("Disconnect") }, plain, true, "STARTOFF", disconnect.as_ref()) {
            ui.blocked = outer;
            Self::net(ctx, NetRequest::Disconnect);
            return Nav::Stay;
        }
        self.messages(ui, ctx, &g, rg.messages, art);
        // Send to: everyone, or another human.
        let others: Vec<(u32, String)> = g.players.iter().filter(|p| p.other_human()).map(|p| (p.dpid, p.name.clone())).collect();
        if self.send_to.is_some_and(|d| !others.iter().any(|o| o.0 == d)) {
            self.send_to = None;
        }
        let mut names = vec![ctx.tr("Everyone")];
        names.extend(others.iter().map(|o| o.1.clone()));
        let mut at = self.send_to.and_then(|d| others.iter().position(|o| o.0 == d)).map_or(0, |i| i + 1);
        if ui.select("mp.sendto", rg.send_to, &names, &mut at, true) {
            self.send_to = at.checked_sub(1).map(|i| others[i].0);

        }
        // Priority is independent of the recipient.
        if art {
            let sheet = ctx.art.ui_image("STDCHECK");
            priority_check(ui, &mut self.priority, sheet.as_ref());
        } else {
            let pr = rg.private;
            ui.checkbox("mp.private", [pr[0] + (pr[2] - 12.0) / 2.0, pr[1], 12.0, pr[3]], "", &mut self.priority, true);
        }
        let entered = field_entered(ui, "mp.entry", rg.entry, &mut self.entry, CHAT_MAX_CLASSIC);
        let can_send = !art || !ui.editing_text("mp.entry").unwrap_or(&self.entry).trim().is_empty();
        if ui.button_art("mp.send", rg.send, &if art { String::new() } else { ctx.tr("Send") }, plain, can_send, crate::bitmap::ui::PRESS_SOUND, send.as_ref()) || entered {
            self.send(ctx);
        }
        // GO: the host starts (what stops it said on the button), a guest is Ready or not.
        let go_label = ctx.tr(if g.is_host { "GO" } else if g.ready { "Not Ready" } else { "Ready" });
        let go_r = rg.go;
        let sheet = art.then(|| ctx.art.ui_image(if g.is_host { "GOBTN" } else if g.ready { "NREDYBTN" } else { "READYBTN" })).flatten();
        let blocked = g.is_host && g.go_problem.is_some();
        let go_style = if art && g.is_host { ButtonStyle::AnimatedGo } else { plain };
        if ui.button_art("mp.go", go_r, &go_label, go_style, !art || !blocked, "GOOFF", sheet.as_ref()) {
            Self::net(ctx, NetRequest::Go);
        }
        if !art && blocked {
            ui.round_box(go_r, 3.0, 0.0, [0, 0, 0, 102], [0, 0, 0, 102], [0; 4], None);
        }
        ui.blocked = outer;
        if let Some((dpid, name)) = self.kick.clone() {
            match modal_box(ui, ctx.strings, &ctx.t("Remove <<1>> from the game?", &[&name]), &["Cancel", "OK"]) {
                Some(1) => {
                    self.kick = None;
                    Self::net(ctx, NetRequest::Kick { dpid });
                }
                Some(_) => self.kick = None,
                None => {}
            }
        }
        Nav::Stay
    }

    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        self.kick.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::{NetView, PlayerRow};

    #[test]
    fn priority_check_uses_blue_hover_frames_and_only_sounds_on_toggle() {
        use crate::bitmap::draw::DrawList;
        use crate::bitmap::ui::{Input, Skin, StageMap, UiState};
        let sheet = Image::new(8, 20, 100, vec![0; 20 * 100 * 4]);
        let fonts = Default::default();
        let mut selected = false;
        for (hover, pressed, row, sound) in [
            (false, false, 0, None),
            (true, false, 2, None),
            (true, true, 2, Some("CHECKON")),
            (false, false, 1, None),
            (true, false, 3, None),
            (true, true, 3, Some("CHECKOFF")),
        ] {
            let input = Input { pointer: hover.then_some([198.0, 383.0]), pressed, ..Default::default() };
            let mut state = UiState::default();
            let mut out = DrawList::default();
            let mut ui = Ui::new(&input, &mut state, &mut out, &fonts, StageMap::fit(640.0, 480.0), Skin::Classic);
            priority_check(&mut ui, &mut selected, Some(&sheet));
            ui.finish();
            assert_eq!(out.over[0].src, [0.0, row as f32 * 20.0, 20.0, 20.0]);
            assert_eq!(state.sounds, sound.map(|s| (s, 0.6)).into_iter().collect::<Vec<_>>());
        }
        assert!(!selected);
    }

    fn game(host: bool) -> NetView {
        let players = vec![
            PlayerRow { dpid: 1, name: "Ann".into(), label: "Ann (Owner)".into(), local: true, ..Default::default() },
            PlayerRow { dpid: 2, name: "Ben".into(), label: "Ben".into(), ..Default::default() },
        ];
        NetView { game: Some(LobbyView { rooms: true, name: "Room".into(), is_host: host, players, laps: 3, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn without_a_game_it_goes_to_connect_and_with_one_it_applies_the_race() {
        let mut h = Harness::new();
        let none = NetView::default();
        let (mut s, a) = h.with(&none, Multiplayer::new);
        assert!(a.is_empty());
        assert_eq!(h.frame(&mut s, &none, None, "", vec![]).0, Nav::Replace(Route::NetConnect));
        let net = game(true);
        let (_, a) = h.with(&net, Multiplayer::new);
        assert_eq!(a, vec![MenuAction::Net(NetRequest::ApplyRaceConfig)]);
    }

    #[test]
    fn go_send_and_a_private_line() {
        let mut h = Harness::new();
        let net = game(true);
        let (mut s, _) = h.with(&net, Multiplayer::new);
        h.frame(&mut s, &net, None, "", vec![]);
        let go = MODERN.go;
        let (_, a) = h.frame(&mut s, &net, Some([go[0] + 10.0, go[1] + 10.0]), "", vec![]);
        assert!(a.contains(&MenuAction::Net(NetRequest::Go)), "{a:?}");
        s.entry = "hi".into();
        s.send_to = Some(2);
        s.priority = true;
        let send = MODERN.send;
        let (_, a) = h.frame(&mut s, &net, Some([send[0] + 5.0, send[1] + 5.0]), "", vec![]);
        assert!(a.contains(&MenuAction::Net(NetRequest::Chat { text: "hi".into(), to: Some(2), priority: true })), "{a:?}");
        assert!(s.entry.is_empty());
        // The host's x on Ben's row asks first, then removes him.
        s.kick = Some((2, "Ben".into()));
        let (_, a) = h.frame(&mut s, &net, None, "", vec![]);
        assert!(a.is_empty());
        let mut back = Harness::new();
        let ((), _) = back.with(&net, |ctx| assert!(s.back(ctx)));
        assert!(s.kick.is_none());
    }
}
