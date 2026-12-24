//! Chat over a network race, ported from OpenMTM2 `src/ui/race-chat.js` (`createRaceChat`), laid out as multiplayer
//! shooters lay theirs (the rules are `omc_rules::chat`, game/chat.js):
//!
//! - The feed, bottom left: the last few lines, each fading after a few seconds. A sender's name is in their truck's
//!   colour (a team's in a mode with teams); team and private lines are tagged, notices dim. A repeated line counts up
//!   ("x3"), and one sender's run of lines is held to three.
//! - The box (the Chat key, Enter): the game's 20-line history behind it, Page Up and Page Down to scroll it, Tab to
//!   change who it sends to (All, Team, Reply), the characters left, and the commands /w, /r, /t, /a, /mute, /unmute
//!   and /help. Enter sends, Escape closes.
//! - The quick-message wheel for a gamepad: hold View (Back) while driving, point the right stick, let go to send.
//! - The players' latency, top right, while Options, Multiplayer, Latency display is on.
//! - A player leaving, told once in the chat and in the race's caption.
//!
//! A single-player race may have the box too (`local`; Options, Advanced, OMTM2: Chat box in single player): a log of
//! the announcer's text commentary and the race's messages in place of the caption bar, and lines the player types,
//! which only they see (`RaceChat::local`).
//!
//! Drawn with egui over the race (the page's DOM overlay in OpenMTM2), in the race's egui pass.

use crate::net::Net;
use egui::{Align2, Color32, Context, FontId, Id, Key, Pos2, RichText};
use omc_rules::chat::{chat_channels, chat_settings, chat_shown, feed_add, feed_live, feed_opacity, next_channel, parse_chat, set_muted, wheel_slot, ChatLine, FeedItem, Said, CHAT_HELP, CHAT_HISTORY, CHAT_MAX_CLASSIC, CHAT_MAX_ROOMS, QUICK_MESSAGES};
use omc_rules::settings::Settings;
use std::collections::HashMap;
use std::time::Instant;

/// The trucks' own colours, by entrant, for a name with no team (`TRUCK_COLOURS`).
const TRUCK_COLOURS: [Color32; 8] = [
    Color32::from_rgb(0xff, 0xd2, 0x3f),
    Color32::from_rgb(0x7f, 0xd6, 0xff),
    Color32::from_rgb(0xff, 0x9f, 0x5a),
    Color32::from_rgb(0xb9, 0x8c, 0xff),
    Color32::from_rgb(0x7f, 0xf0, 0x9a),
    Color32::from_rgb(0xff, 0x7f, 0xb4),
    Color32::from_rgb(0xf2, 0xf2, 0xf2),
    Color32::from_rgb(0x5a, 0xe0, 0xd0),
];
/// The standard mapping's View (Back) button, and the right stick's axes.
const PAD_VIEW: usize = 8;
/// A player leaving is told once in this long (`LEFT_WINDOW_MS`).
const LEFT_WINDOW_MS: f64 = 8000.0;

/// What the chat asks the race to do.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatOut {
    /// A line to everyone, or privately to one player (`session.chat(text, to)`).
    Say { text: String, to: Option<u32> },
    /// A line to the teammates the race knows (`session.teamChat(text, ids)`).
    Team { text: String, to: Vec<u32> },
    /// A quick message (`session.quick(text)`).
    Quick(String),
    /// A line in the race's caption (a player leaving).
    Caption(String),
    /// The muted list changed: the settings are stored.
    Saved,
}

/// One entrant as the chat knows it: who drives it in the session (`member`; none for a computer truck), for the
/// names' colours.
#[derive(Debug, Clone)]
pub struct ChatEntrant {
    pub member: Option<u32>,
}

/// The chat over a network race.
pub struct RaceChat {
    entrants: Vec<ChatEntrant>,
    max_length: usize,
    feed: Vec<FeedItem>,
    channel: &'static str,
    /// The box is open: keys go to the line, not to the truck (`typing`).
    pub typing: bool,
    input: String,
    focus: bool,
    /// Frames since the box opened: the key that opened it is no line's end.
    opened: u32,
    /// The net log's lines already taken.
    seen: u64,
    left_at: HashMap<String, f64>,
    wheel_open: bool,
    slot: Option<usize>,
    clock: Instant,
    out: Vec<ChatOut>,
    /// Each entrant's team in an extension mode with teams (`teamOf`), none in a plain race.
    teams: Vec<Option<u32>>,
    /// A single-player race's box (`local`): the player's name; nothing is sent anywhere.
    local: Option<String>,
    /// A single-player race's history (`localLog`; a network race's is the session's log, app/net.js).
    local_log: Vec<ChatLine>,
}

impl RaceChat {
    /// `createRaceChat({ context, view, entrants })` for a network race; the session's lines from now on.
    pub fn new(entrants: Vec<ChatEntrant>, rooms: bool, net: &Net) -> RaceChat {
        let seen = net.game.as_ref().map_or(0, |g| g.lines_added);
        RaceChat {
            entrants,
            max_length: if rooms { CHAT_MAX_ROOMS } else { CHAT_MAX_CLASSIC },
            feed: Vec::new(),
            channel: "all",
            typing: false,
            input: String::new(),
            focus: false,
            opened: 0,
            seen,
            left_at: HashMap::new(),
            wheel_open: false,
            slot: None,
            clock: Instant::now(),
            teams: Vec::new(),
            out: Vec::new(),
            local: None,
            local_log: Vec::new(),
        }
    }

    /// `createRaceChat({ context, view, entrants, local: { name } })` for a single-player race (race.js `soloChat`):
    /// the box's own history, the classic game's line length, and `name` on the player's lines.
    pub fn local(name: String) -> RaceChat {
        RaceChat { local: Some(name), ..RaceChat::new(Vec::new(), false, &Net::default()) }
    }

    /// Whether this is a single-player race's box (`local`).
    pub fn is_local(&self) -> bool {
        self.local.is_some()
    }

    /// The chat's settings (`options`): a single-player box always shows its lines, the network chat's "off" is for
    /// other players.
    fn options(&self, settings: &Settings) -> omc_rules::options_lists::ChatSettings {
        let mut o = chat_settings(&settings.net);
        if self.local.is_some() {
            o.mode = "all";
        }
        o
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.0
    }

    /// What the chat asks of the race since the last call.
    pub fn take_out(&mut self) -> Vec<ChatOut> {
        std::mem::take(&mut self.out)
    }

    fn index_of(&self, line: &ChatLine) -> Option<usize> {
        if line.own {
            return Some(0);
        }
        self.entrants.iter().position(|e| e.member.is_some() && e.member == line.from)
    }

    /// The race's teams this frame (race.js `teamOf`: the mode's state's `teams`).
    pub fn set_teams(&mut self, teams: Vec<Option<u32>>) {
        self.teams = teams;
    }

    fn team_of(&self, i: usize) -> Option<u32> {
        self.teams.get(i).copied().flatten()
    }

    /// The other people on the player's team, as member ids (`teammates`).
    fn teammates(&self) -> Vec<u32> {
        let Some(mine) = self.team_of(0) else { return Vec::new() };
        self.entrants.iter().enumerate().filter(|&(i, _)| i > 0 && self.team_of(i) == Some(mine)).filter_map(|(_, e)| e.member).collect()
    }

    /// A name's colour: its team's in a mode with teams, else its truck's.
    fn colour_of(&self, line: &ChatLine) -> Color32 {
        match self.index_of(line) {
            Some(i) => match self.team_of(i) {
                Some(team) => {
                    let hex = omc_rules::extensions::teams::TEAM_COLOURS[team as usize % omc_rules::extensions::teams::TEAM_COLOURS.len()];
                    let v = u32::from_str_radix(&hex[1..], 16).unwrap_or(0xffffff);
                    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
                }
                None => TRUCK_COLOURS[i % TRUCK_COLOURS.len()],
            },
            None => TRUCK_COLOURS[6],
        }
    }

    /// `sendTeam(words)`: to the teammates where the room server routes team lines.
    fn send_team(&mut self, words: String, net: &Net, settings: &Settings, t: &dyn Fn(&str, &[String]) -> String) {
        if !net.game.as_ref().is_some_and(|g| g.session.can_team_chat()) {
            return self.tell(t("This game has no team chat.", &[]), settings);
        }
        let to = self.teammates();
        if to.is_empty() {
            return self.tell(t("You have no teammates in this race.", &[]), settings);
        }
        self.out.push(ChatOut::Team { text: words, to });
    }

    /// Whether `name` leaving has been told already; marks it told (`toldLeft`).
    fn told_left(&mut self, name: &str) -> bool {
        let key = name.to_lowercase();
        let at = self.now();
        let before = self.left_at.insert(key, at);
        before.is_some_and(|b| at - b < LEFT_WINDOW_MS)
    }

    /// The race's own "gone" for a player (`left`): told once, in the chat and the caption.
    pub fn left(&mut self, name: &str, t: &dyn Fn(&str) -> String, settings: &Settings) {
        if self.told_left(name) {
            return;
        }
        let text = format!("{name} {}.", t("has left the race"));
        self.out.push(ChatOut::Caption(text.clone()));
        self.show(ChatLine { text, notice: true, code: Some("left".into()), who: Some(name.into()), told: true, ..Default::default() }, settings);
    }

    /// A line in the feed (`show`).
    pub fn show(&mut self, line: ChatLine, settings: &Settings) {
        if line.notice && line.code.as_deref() == Some("left") && !line.told {
            if let Some(who) = line.who.clone() {
                if self.told_left(&who) {
                    return;
                }
                self.out.push(ChatOut::Caption(line.text.clone()));
            }
        }
        let o = self.options(settings);
        if !chat_shown(&line, o.mode) {
            return;
        }
        if self.local.is_some() {
            self.local_log.push(line.clone());
            if self.local_log.len() > CHAT_HISTORY {
                self.local_log.remove(0);
            }
        }
        let now = self.now();
        self.feed = feed_add(&self.feed, line, now, o.lines as usize);
    }

    /// A line only this player sees: a command's answer, or in a single-player race a race message (`tell`, race.js
    /// `say`'s `soloChat.notice`).
    pub fn tell(&mut self, text: String, settings: &Settings) {
        self.show(ChatLine::notice(text), settings);
    }

    /// The session's lines as they came (app/net.js keeps the log the box shows).
    pub fn pull(&mut self, net: &Net, settings: &Settings) {
        let Some(g) = net.game.as_ref() else { return };
        let (lines, seen) = g.lines_since(self.seen);
        self.seen = seen;
        for l in lines {
            self.show(l, settings);
        }
    }

    /// `open(wanted)`: the box on a channel (the Chat key opens it on everyone).
    pub fn open(&mut self, wanted: &'static str, net: Option<&Net>, settings: &Settings) {
        if self.options(settings).mode == "off" {
            return;
        }
        let available = self.channels(net);
        self.channel = if available.contains(&wanted) { wanted } else { "all" };
        self.typing = true;
        self.input.clear();
        self.focus = true;
        self.opened = 0;
    }

    pub fn close(&mut self) {
        self.typing = false;
    }

    /// The channels the open box offers: the team where the room routes team lines and the player has teammates
    /// (an extension mode's teams), a reply when someone sent a private line.
    fn channels(&self, net: Option<&Net>) -> Vec<&'static str> {
        let game = net.and_then(|n| n.game.as_ref());
        let reply = game.is_some_and(|g| g.last_private.is_some());
        let team = game.is_some_and(|g| g.session.can_team_chat()) && !self.teammates().is_empty();
        chat_channels(team, reply)
    }

    /// A typed line (`send`).
    fn send(&mut self, text: &str, net: Option<&Net>, settings: &mut Settings, t: &dyn Fn(&str, &[String]) -> String) {
        // Alone in the race: a line is the player's own, seen by them only.
        if let Some(name) = self.local.clone() {
            match parse_chat(text, &[]) {
                Said::Say(words) | Said::Team(words) => {
                    if !words.is_empty() {
                        self.show(ChatLine { name, text: words, own: true, ..Default::default() }, settings);
                    }
                    return;
                }
                Said::Help => {
                    for line in CHAT_HELP {
                        self.tell(t(line, &[]), settings);
                    }
                    return;
                }
                Said::Mute(name) => return self.mute(&name, true, settings, t),
                Said::Unmute(name) => return self.mute(&name, false, settings, t),
                _ => return self.tell(t("No other players in this race.", &[]), settings),
            }
        }
        let Some(net) = net else { return };
        let Some(g) = net.game.as_ref() else { return };
        let st = g.session.state();
        let others: Vec<(u32, String)> = st.players.iter().filter(|p| !p.local && !p.computer).map(|p| (p.dpid, p.name.clone())).collect();
        let names: Vec<String> = others.iter().map(|(_, n)| n.clone()).collect();
        let last = g.last_private.clone();
        match parse_chat(text, &names) {
            Said::Say(words) => {
                if words.is_empty() {
                    return;
                }
                match (self.channel, &last) {
                    ("team", _) => self.send_team(words, net, settings, t),
                    ("reply", Some((from, _))) => self.out.push(ChatOut::Say { text: words, to: Some(*from) }),
                    _ => self.out.push(ChatOut::Say { text: words, to: None }),
                }
            }
            Said::Team(words) => self.send_team(words, net, settings, t),
            Said::Reply(words) => match last {
                Some((from, _)) => self.out.push(ChatOut::Say { text: words, to: Some(from) }),
                None => self.tell(t("Nobody has sent you a private line yet.", &[]), settings),
            },
            Said::Whisper { name, text } => match others.iter().find(|(_, n)| *n == name) {
                Some((id, _)) => self.out.push(ChatOut::Say { text, to: Some(*id) }),
                None => self.tell(t("No player is called <<1>>.", &[name]), settings),
            },
            Said::NoPlayer(name) => self.tell(t("No player is called <<1>>.", &[name]), settings),
            Said::Mute(name) => self.mute(&name, true, settings, t),
            Said::Unmute(name) => self.mute(&name, false, settings, t),
            Said::Help => {
                for line in CHAT_HELP {
                    self.tell(t(line, &[]), settings);
                }
            }
            Said::Usage(command) => self.tell(t("/<<1>> needs more words. /help lists the commands.", &[command]), settings),
            Said::Unknown(name) => self.tell(t("No command /<<1>>. /help lists the commands.", &[name]), settings),
        }
    }

    /// `/mute name` and `/unmute name`: the muted list kept in the settings, and the answer.
    fn mute(&mut self, name: &str, on: bool, settings: &mut Settings, t: &dyn Fn(&str, &[String]) -> String) {
        settings.net.muted = set_muted(&chat_settings(&settings.net).muted, name, on);
        self.out.push(ChatOut::Saved);
        self.tell(t(if on { "<<1>> is muted." } else { "<<1>> is no longer muted." }, &[name.to_string()]), settings);
    }

    /// The wheel owns the right stick while the View button opens quick chat.
    pub fn reserves_right_stick(&self, held: bool, driving: bool, settings: &Settings) -> bool {
        self.wheel_open || (held && driving && !self.typing && self.options(settings).mode != "off")
    }

    /// The gamepad's wheel (the frame loop's part): `pad` the pad's buttons and axes while the race is driven.
    pub fn pad(&mut self, pad: Option<(&[bool], &[f64])>, driving: bool, settings: &Settings, t: &dyn Fn(&str, &[String]) -> String) {
        let held = pad.is_some_and(|(b, _)| b.get(PAD_VIEW).copied().unwrap_or(false));
        if held && !self.wheel_open && driving && self.options(settings).mode != "off" {
            self.wheel_open = true;
        }
        if !self.wheel_open {
            return;
        }
        if held {
            let axes = pad.map(|(_, a)| a).unwrap_or(&[]);
            self.slot = wheel_slot(axes.get(2).copied().unwrap_or(0.0), axes.get(3).copied().unwrap_or(0.0), QUICK_MESSAGES.len(), 0.5);
            return;
        }
        // Let go: the message pointed at goes, nothing with the stick at rest.
        self.wheel_open = false;
        if let Some(s) = self.slot.take() {
            match self.local.clone() {
                Some(name) => self.show(ChatLine { name, text: t(QUICK_MESSAGES[s], &[]), own: true, quick: true, ..Default::default() }, settings),
                None => self.out.push(ChatOut::Quick(t(QUICK_MESSAGES[s], &[]))),
            }
        }
    }

    /// The feed, the box, the wheel and the latency panel, in the race's egui pass.
    pub fn ui(&mut self, ctx: &Context, net: Option<&Net>, settings: &mut Settings, t: &dyn Fn(&str, &[String]) -> String) {
        let now = self.now();
        let o = self.options(settings);
        let game = net.and_then(|n| n.game.as_ref());
        self.feed = feed_live(&self.feed, now, f64::from(o.fade_s));
        let screen = ctx.content_rect();
        let font = FontId::proportional(14.0);
        // ---- The latency panel, top right ----
        if settings.net.latency_display {
            if let Some(g) = game {
                let players: Vec<_> = g.session.state().players.into_iter().filter(|p| !p.computer).collect();
                egui::Area::new(Id::unique("race-ping")).anchor(Align2::RIGHT_TOP, [-10.0, 8.0]).interactable(false).show(ctx, |ui| {
                    egui::Frame::new().fill(Color32::from_black_alpha(115)).inner_margin(egui::Margin::symmetric(8, 4)).corner_radius(4.0).show(ui, |ui| {
                        for p in players {
                            let ms = omc_net::legacy_session::latency_ms(p.local, p.latency);
                            let (dot, text) = match ms {
                                None => (Color32::from_rgb(0x8a, 0x8f, 0x99), if p.local { t("Local", &[]) } else { "-".into() }),
                                Some(ms) if ms < 120.0 => (Color32::from_rgb(0x3f, 0xd1, 0x6a), format!("{ms} ms")),
                                Some(ms) if ms < 250.0 => (Color32::from_rgb(0xff, 0xd2, 0x3f), format!("{ms} ms")),
                                Some(ms) => (Color32::from_rgb(0xff, 0x44, 0x36), format!("{ms} ms")),
                            };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&p.name).monospace().size(11.0).color(Color32::from_gray(0xe6)));
                                ui.add_space(12.0);
                                ui.label(RichText::new("\u{25CF}").size(11.0).color(dot));
                                ui.label(RichText::new(text).monospace().size(11.0).color(Color32::from_gray(0xe6)));
                            });
                        }
                    });
                });
            }
        }
        // ---- The feed, bottom left (stepping aside while the box is open) ----
        if !self.typing && !self.feed.is_empty() {
            let items = self.feed.clone();
            egui::Area::new(Id::unique("race-chat")).anchor(Align2::LEFT_BOTTOM, [12.0, -72.0]).interactable(false).show(ctx, |ui| {
                ui.set_max_width((screen.width() * 0.6).min(560.0));
                for item in &items {
                    let alpha = feed_opacity(item.at, now, f64::from(o.fade_s)) as f32;
                    egui::Frame::new().fill(Color32::from_black_alpha((107.0 * alpha) as u8)).inner_margin(egui::Margin::symmetric(8, 2)).corner_radius(4.0).show(ui, |ui| {
                        self.line(ui, &item.line, item.count, alpha, &font, t);
                    });
                }
            });
        }
        // ---- The box ----
        if self.typing {
            self.opened += 1;
            let (tab, page_up, page_down, escape) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Tab), i.consume_key(egui::Modifiers::NONE, Key::PageUp), i.consume_key(egui::Modifiers::NONE, Key::PageDown), i.consume_key(egui::Modifiers::NONE, Key::Escape)));
            if tab {
                self.channel = next_channel(self.channel, &self.channels(net));
            }
            if escape {
                self.close();
                return;
            }
            let log: &[ChatLine] = if self.local.is_some() { &self.local_log } else { game.map_or(&[], |g| g.log.as_slice()) };
            let history: Vec<ChatLine> = log.iter().filter(|l| chat_shown(l, o.mode)).cloned().collect();
            let history: Vec<ChatLine> = history.into_iter().rev().take(CHAT_HISTORY).collect::<Vec<_>>().into_iter().rev().collect();
            let (chip, edge) = match self.channel {
                "team" => (Color32::from_rgb(0x23, 0x75, 0x3e), Color32::from_rgb(0x3f, 0xd1, 0x6a)),
                "reply" => (Color32::from_rgb(0x9a, 0x5a, 0x12), Color32::from_rgb(0xff, 0xb0, 0x57)),
                _ => (Color32::from_rgb(0x3a, 0x42, 0x58), Color32::from_rgb(0xf2, 0xc1, 0x4e)),
            };
            let mut sent = None;
            let width = (screen.width() - 24.0).min(560.0);
            egui::Area::new(Id::unique("race-chat-box")).anchor(Align2::LEFT_BOTTOM, [12.0, -24.0]).order(egui::Order::Foreground).show(ctx, |ui| {
                egui::Frame::new().fill(Color32::from_rgba_unmultiplied(8, 10, 18, 184)).inner_margin(8.0).corner_radius(6.0).show(ui, |ui| {
                    ui.set_width(width);
                    let scroll = egui::ScrollArea::vertical().max_height((screen.height() * 0.32).min(196.0)).stick_to_bottom(true).auto_shrink([false, true]);
                    let mut scroll = scroll;
                    if page_up || page_down {
                        let h = (screen.height() * 0.32).min(196.0) - 20.0;
                        scroll = scroll.vertical_scroll_offset(0.0f32.max(if page_up { -h } else { h }));
                    }
                    scroll.show(ui, |ui| {
                        for l in &history {
                            self.line(ui, l, 1, 1.0, &font, t);
                        }
                    });
                    ui.horizontal(|ui| {
                        let label = match (self.channel, game.and_then(|g| g.last_private.clone())) {
                            ("reply", Some((_, name))) => format!("{} {name}", t("Reply", &[]).to_uppercase()),
                            ("team", _) => t("Team", &[]).to_uppercase(),
                            ("reply", None) => t("Reply", &[]).to_uppercase(),
                            _ => t("All", &[]).to_uppercase(),
                        };
                        let b = egui::Button::new(RichText::new(label).size(11.0).strong().color(Color32::WHITE)).fill(chip).min_size(egui::vec2(56.0, 22.0));
                        if ui.add(b).on_hover_text(t("Tab: who the line goes to", &[])).clicked() {
                            self.channel = next_channel(self.channel, &self.channels(net));
                            self.focus = true;
                        }
                        let left = self.max_length.saturating_sub(self.input.chars().count());
                        let edit = egui::TextEdit::singleline(&mut self.input).char_limit(self.max_length).font(font.clone()).desired_width(width - 120.0).text_color(Color32::WHITE).background_color(Color32::from_black_alpha(153));
                        let r = ui.add(edit);
                        ui.painter().rect_stroke(r.rect, 4.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                        if self.focus {
                            r.request_focus();
                            self.focus = false;
                        }
                        ui.label(RichText::new(left.to_string()).size(11.0).color(Color32::from_rgb(0x9a, 0xa3, 0xb8)));
                        if r.lost_focus() {
                            if ui.input(|i| i.key_pressed(Key::Enter)) && self.opened > 1 {
                                sent = Some(std::mem::take(&mut self.input));
                            } else if !tab && !page_up && !page_down {
                                // A click away closes the box (`blur`).
                                sent = Some(String::new());
                            } else {
                                self.focus = true;
                            }
                        }
                    });
                });
            });
            if let Some(text) = sent {
                let text = text.trim().to_string();
                if !text.is_empty() {
                    self.send(&text, net, settings, t);
                }
                self.close();
            }
        }
        // ---- The gamepad's wheel ----
        if self.wheel_open {
            let c = screen.center();
            let r = (screen.width().min(screen.height()) * 0.8).min(420.0) / 2.0;
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("race-chat-wheel")));
            painter.circle_filled(c, r, Color32::from_rgba_unmultiplied(8, 10, 18, 178));
            painter.circle_filled(c, r * 0.22, Color32::from_rgba_unmultiplied(8, 10, 18, 64));
            painter.text(c, Align2::CENTER_CENTER, t("Quick message", &[]).to_uppercase(), FontId::proportional(11.0), Color32::from_rgb(0x9a, 0xa3, 0xb8));
            for (i, m) in QUICK_MESSAGES.iter().enumerate() {
                let a = i as f32 / QUICK_MESSAGES.len() as f32 * std::f32::consts::TAU;
                let p = Pos2::new(c.x + 0.8 * r * a.sin(), c.y - 0.8 * r * a.cos());
                let text = t(m, &[]);
                let selected = self.slot == Some(i);
                let galley = painter.layout_no_wrap(text, FontId::proportional(14.0), if selected { Color32::from_rgb(0x11, 0x11, 0x11) } else { Color32::WHITE });
                let rect = egui::Rect::from_center_size(p, galley.size() + egui::vec2(16.0, 8.0));
                if selected {
                    painter.rect_filled(rect, 4.0, Color32::from_rgb(0xf2, 0xc1, 0x4e));
                }
                painter.galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
            }
        }
    }

    /// One line: its tag, the sender in their colour, the text, the repeat count (`lineNode`).
    fn line(&self, ui: &mut egui::Ui, line: &ChatLine, count: u32, alpha: f32, font: &FontId, t: &dyn Fn(&str, &[String]) -> String) {
        let fade = |c: Color32| c.gamma_multiply(alpha);
        if line.notice {
            ui.label(RichText::new(&line.text).font(font.clone()).italics().color(fade(Color32::from_rgb(0xb6, 0xc4, 0xff))));
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let tag = if line.team {
                Some((t("[Team]", &[]), Color32::from_rgb(0x7f, 0xf0, 0x9a)))
            } else if line.private {
                Some((t(if line.own { "[Private]" } else { "[From]" }, &[]), Color32::from_rgb(0xff, 0xb0, 0x57)))
            } else if line.quick {
                Some((t("[Quick]", &[]), Color32::from_rgb(0xcf, 0xd6, 0xe6)))
            } else {
                None
            };
            if let Some((tag, c)) = tag {
                ui.label(RichText::new(format!("{} ", tag.to_uppercase())).size(11.0).strong().color(fade(c)));
            }
            ui.label(RichText::new(&line.name).font(font.clone()).strong().color(fade(self.colour_of(line))));
            let text = if line.private { Color32::from_rgb(0xff, 0xd9, 0xa8) } else { Color32::WHITE };
            ui.label(RichText::new(format!(": {}", line.text)).font(font.clone()).color(fade(text)));
            if count > 1 {
                ui.label(RichText::new(format!(" x{count}")).size(11.0).color(fade(Color32::from_rgb(0xf2, 0xc1, 0x4e))));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> RaceChat {
        let entrants = vec![ChatEntrant { member: Some(1) }, ChatEntrant { member: Some(2) }];
        RaceChat::new(entrants, true, &Net::default())
    }

    #[test]
    fn a_player_leaving_is_told_once_whichever_tells_first() {
        let mut c = chat();
        let s = Settings::default();
        let t = |tag: &str| tag.to_string();
        c.left("Ben", &t, &s);
        // The session's notice of the same leaving comes after: not told again.
        c.show(ChatLine { text: "Ben left.".into(), notice: true, code: Some("left".into()), who: Some("Ben".into()), ..Default::default() }, &s);
        let captions: Vec<_> = c.take_out().into_iter().filter(|o| matches!(o, ChatOut::Caption(_))).collect();
        assert_eq!(captions, vec![ChatOut::Caption("Ben has left the race.".into())]);
        assert_eq!(c.feed.len(), 1);
    }

    #[test]
    fn the_names_take_their_trucks_colours_and_chat_off_shows_nothing() {
        let mut c = chat();
        let line = ChatLine { from: Some(2), name: "Ben".into(), text: "hi".into(), ..Default::default() };
        assert_eq!(c.colour_of(&line), TRUCK_COLOURS[1]);
        assert_eq!(c.colour_of(&ChatLine { own: true, ..line.clone() }), TRUCK_COLOURS[0]);
        let mut s = Settings::default();
        s.net.chat = "off".into();
        c.show(line, &s);
        assert!(c.feed.is_empty());
    }

    #[test]
    fn a_single_player_box_logs_the_race_messages_and_keeps_typed_lines_to_itself() {
        let mut c = RaceChat::local("Jo".into());
        let mut s = Settings::default();
        // The network chat's "off" is for other players: the single-player box still shows its lines.
        s.net.chat = "off".into();
        let t = |tag: &str, _: &[String]| tag.to_string();
        c.tell("GOLD on".into(), &s);
        c.show(ChatLine { name: omc_rules::chat::ANNOUNCER.into(), text: "And they're off!".into(), ..Default::default() }, &s);
        c.send("hello", None, &mut s, &t);
        c.send("/w Ben hi", None, &mut s, &t);
        let texts: Vec<_> = c.local_log.iter().map(|l| (l.name.as_str(), l.text.as_str(), l.notice, l.own)).collect();
        assert_eq!(texts, vec![("", "GOLD on", true, false), ("Army", "And they're off!", false, false), ("Jo", "hello", false, true), ("", "No other players in this race.", true, false)]);
        assert!(c.take_out().is_empty());
        assert_eq!(c.feed.len(), 4);
        // Its history is the game's 20 lines.
        for i in 0..30 {
            c.tell(format!("line {i}"), &s);
        }
        assert_eq!(c.local_log.len(), CHAT_HISTORY);
    }

    #[test]
    fn the_wheel_sends_the_message_pointed_at_when_let_go() {
        let mut c = chat();
        let s = Settings::default();
        let t = |tag: &str, _: &[String]| tag.to_string();
        let mut held = vec![false; 17];
        held[PAD_VIEW] = true;
        c.pad(Some((&held, &[0.0, 0.0, 1.0, 0.0])), true, &s, &t);
        assert!(c.wheel_open);
        c.pad(Some((&[false; 17], &[0.0; 4])), true, &s, &t);
        assert_eq!(c.take_out(), vec![ChatOut::Quick("Go go go!".into())]);
    }
}
