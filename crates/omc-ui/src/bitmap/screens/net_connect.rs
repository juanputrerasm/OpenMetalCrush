//! Connect: how to play with others, ported from OpenMTM2 `src/ui/screens/net-connect.js` (its `mount`: `browseServer`,
//! `find`, `joinFound`, the Host and CP3 Join buttons, `showConnection`, `showView`). The game's own Connect, Host a
//! Network Game and Join a Network Game dialogs (MONSTER_EXE_ANALYSIS.md 14.3) in one screen.
//!
//! Online rooms come first; Classic TCP/IP is behind the button in the top corner, as the Races screen's Tournament
//! is. Classic TCP/IP plays with Monster Truck Madness 2 itself and speaks Community Patch 3's own direct connect. In
//! OpenMTM2 it goes through the desktop helper, whose state, pairing token and instructions the card shows; this game
//! opens the sockets itself, so the card is as OpenMTM2 shows it with the helper running and paired (the helper's
//! line, its token box and its hidden help left out). What the buttons start is the app's (`NetRequest`): its answer
//! comes back in the view (the found games, the message line, the Multiplayer screen once a game is entered).

use super::net_kit::{field_entered, heading, label, message, session_name, subheading};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext};
use crate::bitmap::menus::{Nav, Route};
use crate::bitmap::net::NetRequest;
use crate::bitmap::nav::Rect;
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};

/// The default room server (app/net.js `DEFAULT_ROOM_SERVERS[0]`).
pub const DEFAULT_SERVER: &str = "multiplayer.openmtm2.workers.dev";
/// The region the cards go in, on the art and on the modern stage (`regions.connect`, `modernRegions.connect`).
pub const CLASSIC_REGION: Rect = [33.0, 100.0, 573.0, 300.0];
/// The padding inside Classic TCP/IP's Host and Join boxes.
const BOX_PAD: f32 = 8.0;
pub const MODERN_REGION: Rect = [24.0, 70.0, 592.0, 306.0];
const CONNECTIONS: [&str; 2] = ["DirectPlay TCP/IP (every version)", "CP3 direct connect (UDP)"];
const ROW: f32 = 24.0;

pub struct NetConnect {
    server_url: String,
    name: String,
    /// The Players select's index, 2 to 8 (8 by default).
    players: usize,
    migrate: bool,
    host_ip: String,
    cp3_port: String,
    cp3_join_port: String,
}

impl NetConnect {
    pub fn new(ctx: &mut MenuContext) -> NetConnect {
        let net = &ctx.data.settings.net;
        let server_url = if net.server_url.is_empty() { DEFAULT_SERVER.to_string() } else { net.server_url.clone() };
        let port = net.cp3_port.to_string();
        NetConnect {
            server_url,
            name: session_name(&ctx.data.profiles.current_driver().name),
            players: 6,
            migrate: true,
            host_ip: net.last_host.clone(),
            cp3_port: port.clone(),
            cp3_join_port: port,
        }
    }

    fn cp3(ctx: &MenuContext) -> bool {
        ctx.data.settings.net.classic_kind == "cp3"
    }

    /// `portOf`: a port from 1 to 65535, 2350 when the box holds no number.
    fn port_of(text: &str) -> u16 {
        text.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v.trunc().clamp(1.0, 65535.0) as u16).filter(|&p| p > 0).unwrap_or(2350)
    }

    fn net(ctx: &mut MenuContext, r: NetRequest) {
        ctx.actions.push(MenuAction::Net(r));
    }

    /// `browseServer`: the room list of the server typed (the app keeps it as the server and among the recent ones).
    fn browse(ctx: &mut MenuContext, address: &str) {
        let a = address.trim();
        if a.is_empty() {
            Self::net(ctx, NetRequest::Say { text: ctx.tr("Type a room server's address."), error: true });
        } else {
            Self::net(ctx, NetRequest::BrowseRooms { address: a.to_string() });
        }
    }

    fn rooms_card(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, mut y: f32, w: f32) -> f32 {
        let busy = ctx.net.busy;
        y += heading(ui, x, y, &ctx.tr("Online rooms"), true);
        ui.text(FontKind::Body, x, y, &ctx.tr("Join or create an online room on an OpenMTM2 server."), colors::MUTED);
        y += ui.line_height(FontKind::Body) + 6.0;
        let lw = label(ui, x, y, ROW, &ctx.tr("Server"));
        let bw = 110.0;
        let field = [x + lw, y, w - lw - bw - 6.0, ROW];
        let typed = ui.editing_text("net.server").map(String::from).unwrap_or_else(|| self.server_url.clone());
        let entered = field_entered(ui, "net.server", field, &mut self.server_url, 200);
        if typed.is_empty() && ui.editing_text("net.server").is_none() {
            ui.text_in(FontKind::Body, [field[0] + 4.0, field[1], field[2] - 8.0, field[3]], "rooms.example.org", colors::MUTED, Align::Left);
        }
        if ui.button_sound("net.browse", [x + w - bw, y, bw, ROW], &ctx.tr("Browse rooms"), ButtonStyle::Primary, !busy, "STARTOFF") || entered {
            let a = self.server_url.clone();
            Self::browse(ctx, &a);
        }
        y += ROW + 6.0;
        // `.net-server-list`: the default servers, then the ones used before; one click browses one.
        let (mut bx, h) = (x, 20.0);
        let current = ctx.data.settings.net.server_url.clone();
        for (i, address) in ctx.net.servers.clone().iter().enumerate() {
            let bw = ui.text_width(FontKind::Body, address) + 18.0;
            if bx + bw > x + w && bx > x {
                bx = x;
                y += h + 4.0;
            }
            let r = [bx, y, bw, h];
            if ui.button_sound(&format!("net.server.{i}"), r, address, ButtonStyle::Normal, !busy, "STARTOFF") {
                self.server_url = address.clone();
                Self::browse(ctx, address);
            }
            if *address == current {
                ui.frame_rect(r, [0xf2, 0xa5, 0x16, 255]);
            }
            bx += bw + 4.0;
        }
        y + h + 6.0
    }

    fn classic_card(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, mut y: f32, w: f32, bottom: f32) -> f32 {
        let busy = ctx.net.busy;
        y += heading(ui, x, y, &ctx.tr("Classic TCP/IP"), false);
        y += ui.paragraph(
            FontKind::Body,
            [x, y, w, 60.0],
            &ctx.tr("Plays with Monster Truck Madness 2 itself and with other OpenMTM2 players. DirectPlay plays with every version (2.00.42, the patched game, Community Patch 3); CP3 direct connect is Community Patch 3's own UDP connection."),
            colors::MUTED,
        ) + 6.0;
        let lw = label(ui, x, y, ROW, &ctx.tr("Connection"));
        let options: Vec<String> = CONNECTIONS.iter().map(|s| ctx.tr(s)).collect();
        let mut kind = usize::from(Self::cp3(ctx));
        if ui.select("net.connection", [x + lw, y, (w - lw).min(260.0), ROW], &options, &mut kind, true) {
            ctx.data.settings.net.classic_kind = if kind == 1 { "cp3" } else { "dplay" }.into();
            ctx.data.dirty.settings = true;
            Self::net(ctx, NetRequest::Say { text: String::new(), error: false });
        }
        y += ROW + 6.0;
        let cp3 = Self::cp3(ctx);
        // `.net-columns`: 1fr 1.3fr, 12 px apart.
        let left_w = ((w - 12.0) / 2.3).floor();
        let (rx, rw) = (x + left_w + 12.0, w - left_w - 12.0);

        // Host a game and Join a game each in a box of its own down to the panel's foot, the message under them (OMC,
        // user 2026-12-14).
        ui.section_box([x, y, left_w, bottom - y]);
        ui.section_box([rx, y, rw, bottom - y]);
        let (hx, hw, jx, jw) = (x + BOX_PAD, left_w - 2.0 * BOX_PAD, rx + BOX_PAD, rw - 2.0 * BOX_PAD);
        let y = y + 2.0;

        // ---- Host ----
        let mut ly = y + subheading(ui, hx, y, &ctx.tr("Host a game"));
        if cp3 {
            let l = label(ui, hx, ly, ROW, &ctx.tr("UDP port"));
            ui.text_field("net.cp3port", [hx + l, ly, 70.0, ROW], &mut self.cp3_port, 5);
            ly += ROW + 6.0;
        } else {
            let l = label(ui, hx, ly, ROW, &ctx.tr("Game name"));
            ui.text_field("net.name", [hx + l, ly, hw - l, ROW], &mut self.name, 60);
            ly += ROW + 6.0;
            let l = label(ui, hx, ly, ROW, &ctx.tr("Players"));
            let counts: Vec<String> = (2..=8).map(|n: u32| n.to_string()).collect();
            ui.select("net.players", [hx + l, ly, 60.0, ROW], &counts, &mut self.players, true);
            ly += ROW + 6.0;
            ui.checkbox("net.migrate", [hx, ly, hw, 20.0], &ctx.tr("Another player hosts if you leave"), &mut self.migrate, true);
            ly += 26.0;
        }
        if ui.button_sound("net.host", [hx, ly, 90.0, ROW], &ctx.tr("Host"), ButtonStyle::Primary, !busy, "STARTOFF") {
            if cp3 {
                let port = Self::port_of(&self.cp3_port);
                ctx.data.settings.net.cp3_port = port;
                ctx.data.dirty.settings = true;
                Self::net(ctx, NetRequest::HostCp3 { port });
            } else {
                Self::net(ctx, NetRequest::HostClassic { name: self.name.trim().to_string(), max_players: self.players as u32 + 2, migrate_host: self.migrate });
            }
        }
        ly += ROW + 6.0;

        // ---- Join ----
        let mut ry = y + subheading(ui, jx, y, &ctx.tr("Join a game"));
        let l = label(ui, jx, ry, ROW, &ctx.tr("Host"));
        let field = [jx + l, ry, jw - l, ROW];
        let entered = field_entered(ui, "net.hostip", field, &mut self.host_ip, 64);
        if self.host_ip.is_empty() && ui.editing_text("net.hostip").is_none() {
            ui.text_in(FontKind::Body, [field[0] + 4.0, field[1], field[2] - 8.0, field[3]], &ctx.tr("Host's IP address"), colors::MUTED, Align::Left);
        }
        ry += ROW + 6.0;
        if cp3 {
            let l = label(ui, jx, ry, ROW, &ctx.tr("Port"));
            ui.text_field("net.cp3joinport", [jx + l, ry, 70.0, ROW], &mut self.cp3_join_port, 5);
            ry += ROW + 6.0;
            if ui.button_sound("net.cp3join", [jx, ry, 90.0, ROW], &ctx.tr("Join"), ButtonStyle::Primary, !busy, "STARTOFF") || entered {
                let ip = self.host_ip.trim().to_string();
                if ip.is_empty() {
                    Self::net(ctx, NetRequest::Say { text: ctx.tr("Type the host's IP address."), error: true });
                } else {
                    let port = Self::port_of(&self.cp3_join_port);
                    ctx.data.settings.net.last_host = ip.clone();
                    ctx.data.settings.net.cp3_port = port;
                    ctx.data.dirty.settings = true;
                    Self::net(ctx, NetRequest::JoinCp3 { ip, port });
                }
            }
            ry += ROW + 6.0;
        } else {
            let find = ui.button("net.find", [jx, ry, 96.0, ROW], &ctx.tr("Find games"), ButtonStyle::Normal, !busy) || entered;
            let auto = ui.button("net.auto", [jx + 102.0, ry, 96.0, ROW], &ctx.tr("Auto Select"), ButtonStyle::Normal, !busy);
            if find || auto {
                let ip = self.host_ip.trim().to_string();
                ctx.data.settings.net.last_host = ip.clone();
                ctx.data.dirty.settings = true;
                Self::net(ctx, NetRequest::FindGames { ip, auto });
            }
            ry += ROW + 6.0;
            ry = self.sessions(ui, ctx, jx, ry, jw, bottom - BOX_PAD);
        }
        let _ = ly.max(ry);
        bottom
    }

    /// `showSessions`: the games found, each with its Join.
    fn sessions(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, mut y: f32, w: f32, bottom: f32) -> f32 {
        let cols = [w * 0.6, w * 0.22];
        let head = ui.line_height(FontKind::TableHead) + 4.0;
        ui.text(FontKind::TableHead, x + 5.0, y + 2.0, &ctx.tr("Game"), colors::GOLD);
        ui.text(FontKind::TableHead, x + cols[0] + 5.0, y + 2.0, &ctx.tr("Players"), colors::GOLD);
        y += head;
        ui.fill([x, y - 1.0, w, 1.0], [0x2a, 0x32, 0x3a, 255]);
        let found = ctx.net.found.clone();
        if found.is_empty() {
            ui.text(FontKind::Px(12), x + 5.0, y + 3.0, &ctx.tr("No games found yet."), colors::MUTED);
            return y + 20.0;
        }
        // Up to four, as many as the Join box holds.
        let room = ((bottom - y) / 22.0).max(1.0) as usize;
        for (i, s) in found.iter().take(room.min(4)).enumerate() {
            let h = 22.0;
            ui.text_in(FontKind::Px(12), [x + 5.0, y, cols[0] - 10.0, h], &s.name, colors::TEXT, Align::Left);
            ui.text_in(FontKind::Px(12), [x + cols[0] + 5.0, y, cols[1] - 10.0, h], &format!("{}/{}", s.current_players, s.max_players), colors::TEXT, Align::Left);
            if ui.button_sound(&format!("net.join.{i}"), [x + w - 60.0, y + 2.0, 56.0, h - 4.0], &ctx.tr("Join"), ButtonStyle::Normal, !ctx.net.busy, "STARTOFF") {
                Self::net(ctx, NetRequest::JoinFound { instance: s.instance.clone() });
            }
            y += h;
            ui.fill([x, y - 1.0, w, 1.0], [0x2a, 0x32, 0x3a, 255]);
        }
        y
    }
}

impl Screen for NetConnect {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        if ctx.net.game.is_some() {
            return Nav::Replace(Route::Multiplayer);
        }
        let out = frame(ui, ctx, &FrameSpec { title: "Multiplayer", backdrop: Some("NETWORK"), current: Some(BarAction::Multi), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        // The other way to play, in the top corner (`stage-event stage-tourney`).
        let classic = ctx.net.classic_view;
        let other = ctx.tr(if classic { "Online rooms" } else { "Classic TCP/IP" });
        // Left of Options, however long a language words it.
        if ui.button_sound("net.view", ui.utility_rect(10.0, &other), &other, ButtonStyle::Utility, true, "STARTOFF") {
            Self::net(ctx, NetRequest::SetView(!classic));
        }
        let r = if out.art { CLASSIC_REGION } else { MODERN_REGION };
        if out.art { ui.fill(r, [16, 20, 28, 255]); } else { ui.panel(r); }
        let (x, y, w) = (r[0] + 10.0, r[1] + 8.0, r[2] - 20.0);
        let end = if classic { self.classic_card(ui, ctx, x, y, w, r[1] + r[3] - 30.0) } else { self.rooms_card(ui, ctx, x, y, w) };
        let my = (end + 8.0).min(r[1] + r[3] - 22.0);
        message(ui, x, my, w, ctx.net.message.as_ref());
        Nav::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::{LobbyView, NetView};

    #[test]
    fn it_writes_in_the_language_in_force() {
        let mut h = Harness::new();
        h.strings = omc_rules::strings::load_strings("es", Vec::new());
        let net = NetView::default();
        let (mut s, _) = h.with(&net, NetConnect::new);
        h.frame(&mut s, &net, None, "", vec![]);
        for spanish in ["Salas en línea", "Servidor"] {
            assert!(h.texts.iter().any(|t| t == spanish), "{spanish} in {:?}", h.texts);
        }
        assert!(!h.texts.iter().any(|t| t == "Server" || t == "Online rooms"));
    }

    #[test]
    fn in_a_game_it_goes_to_the_multiplayer_screen() {
        let mut h = Harness::new();
        let net = NetView { game: Some(LobbyView::default()), ..Default::default() };
        let (mut s, _) = h.with(&net, NetConnect::new);
        assert_eq!(h.frame(&mut s, &net, None, "", vec![]).0, Nav::Replace(Route::Multiplayer));
    }

    #[test]
    fn the_server_list_browses_and_the_classic_card_hosts() {
        let mut h = Harness::new();
        let net = NetView { servers: vec![DEFAULT_SERVER.into(), "localhost".into()], ..Default::default() };
        let (mut s, _) = h.with(&net, NetConnect::new);
        assert_eq!(s.server_url, DEFAULT_SERVER);
        assert_eq!(s.name, "Ann's Truckin' Game");
        h.frame(&mut s, &net, None, "", vec![]);
        // Browse rooms, at the field row's right end.
        let r = MODERN_REGION;
        let browse = [r[0] + r[2] - 10.0 - 50.0, 0.0];
        let mut hit = None;
        for y in (r[1] as i32..(r[1] + 120.0) as i32).step_by(2) {
            let (_, a) = h.frame(&mut s, &net, Some([browse[0], y as f32]), "", vec![]);
            if let Some(MenuAction::Net(NetRequest::BrowseRooms { address })) = a.into_iter().next() {
                hit = Some(address);
                break;
            }
        }
        assert_eq!(hit.as_deref(), Some(DEFAULT_SERVER));
        // The view's button asks for the classic card (96 px from the right of the row left of the X that quits).
        let asked = (440..560).step_by(4).any(|x| h.frame(&mut s, &net, Some([x as f32, 22.0]), "", vec![]).1.contains(&MenuAction::Net(NetRequest::SetView(true))));
        assert!(asked);
        assert_eq!(NetConnect::port_of("70000"), 65535);
        assert_eq!(NetConnect::port_of("x"), 2350);
    }
}
