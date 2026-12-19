//! Online rooms, ported from OpenMTM2 `src/ui/screens/rooms.js` (its `mount`: `join`, `show`, `refresh`, the Quick
//! Join, Create Room and Join by code buttons, the 10 s poll): the rooms on an OpenMTM2 server, to join or to make.
//! The room itself is the Multiplayer screen, as for a classic game.
//!
//! `invite` is an invite link's `(code, server)` (`?room=CODE&server=address`), joined at once. Connecting to the
//! server, listing, creating and joining are the app's (`NetRequest`): the server's line, its message of the day, what
//! it offers and the list come back in `NetView::rooms`.

use super::net_kit::{field_entered, label, message, padlock, subheading};
use super::Screen;
use crate::bitmap::context::{MenuAction, MenuContext};
use crate::bitmap::menus::{Nav, Route};
use crate::bitmap::net::{NetRequest, RoomRow};
use crate::bitmap::stage::{frame, BarAction, FrameSpec};
use crate::bitmap::ui::{colors, Align, ButtonStyle, FontKind, Ui};

use super::net_connect::{CLASSIC_REGION, MODERN_REGION};

const ROW: f32 = 22.0;
/// The padding inside each section's box.
const PAD: f32 = 8.0;

/// A section's own box (OMC, user 2026-12-14): Create a room, Join by code and Rooms each in one.
fn section_box(ui: &mut Ui, r: [f32; 4]) {
    ui.section_box(r);
}
/// How often the list is asked for again while the screen is up (`setInterval(..., 10000)`).
pub const POLL_MS: f64 = 10000.0;

/// `STATE_TEXT`.
fn state_text(state: &str) -> &str {
    match state {
        "lobby" => "Waiting",
        "loading" => "Loading",
        "racing" => "Racing",
        other => other,
    }
}

pub struct Rooms {
    /// There is a server to show (an invite's, or the one Connect kept).
    has_address: bool,
    room_name: String,
    password: String,
    /// The Players select's value, and the server's limit it was set for.
    max_players: u32,
    limit_seen: u32,
    /// "Hidden room" (OMC, user 2026-12-14; OpenMTM2's "Show it in the list" turned round): a room reached by code only.
    hidden: bool,
    classic: bool,
    relay: bool,
    /// Whether the "A CP4 room" box was shown last frame, so it is ticked each time it appears.
    relay_shown: bool,
    code: String,
    code_password: String,
    /// A locked room's code and the password being typed (`showPrompt`).
    prompt: Option<(String, String)>,
    /// The invite's room last asked a password for (`RoomsView::ask_password`), so it is asked once.
    asked: Option<String>,
    last_poll: f64,
}

impl Rooms {
    pub fn new(ctx: &mut MenuContext, invite: Option<(String, String)>) -> Rooms {
        let address = invite.as_ref().map(|i| i.1.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| ctx.data.settings.net.server_url.clone());
        let has_address = !address.trim().is_empty();
        if has_address && ctx.net.game.is_none() {
            ctx.actions.push(MenuAction::Net(NetRequest::OpenServer { invite: invite.clone() }));
        }
        let name: String = ctx.t("<<1>>'s Truckin' Game", &[&ctx.data.profiles.current_driver().name]).chars().take(40).collect();
        Rooms {
            has_address,
            room_name: name,
            password: String::new(),
            max_players: 8,
            limit_seen: 0,
            hidden: false,
            classic: false,
            relay: false,
            relay_shown: false,
            code: invite.map(|i| i.0).unwrap_or_default(),
            code_password: String::new(),
            prompt: None,
            asked: None,
            last_poll: ctx.now_ms,
        }
    }

    fn net(ctx: &mut MenuContext, r: NetRequest) {
        ctx.actions.push(MenuAction::Net(r));
    }

    fn name_or_default(&self, ctx: &MenuContext) -> String {
        let n = self.room_name.trim();
        if n.is_empty() {
            ctx.t("<<1>>'s Truckin' Game", &[&ctx.data.profiles.current_driver().name]).chars().take(40).collect()
        } else {
            n.to_string()
        }
    }

    /// `join(code, locked)`: a locked room asks its password first.
    fn join(&mut self, ctx: &mut MenuContext, r: &RoomRow) {
        if r.locked {
            self.prompt = Some((r.code.clone(), String::new()));
        } else {
            Self::net(ctx, NetRequest::JoinRoom { code: r.code.clone(), password: String::new() });
        }
    }

    /// The height of the Create a room box: its heading, Name, Password, Players, Hidden room, the boxes the server
    /// offers, Create Room, and the padding.
    fn create_height(ui: &Ui, rooms: &crate::bitmap::net::RoomsView) -> f32 {
        let head = ui.line_height(FontKind::PxBold(13)) + 10.0;
        let extra = if rooms.classic { 24.0 } else { 0.0 } + if rooms.relay { 24.0 } else { 0.0 };
        PAD + head + 3.0 * (ROW + 4.0) + 24.0 + extra + ROW + PAD
    }

    /// Create a room in its own box (OMC, user 2026-12-14); the box's bottom.
    fn create_column(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, y: f32, w: f32) -> f32 {
        let busy = ctx.net.busy;
        let rooms = ctx.net.rooms.clone();
        let boxed = [x, y, w, Self::create_height(ui, &rooms)];
        section_box(ui, boxed);
        let (x, mut y, w) = (x + PAD, y + PAD, w - 2.0 * PAD);
        y += subheading(ui, x, y, &ctx.tr("Create a room"));
        let l = label(ui, x, y, ROW, &ctx.tr("Name"));
        ui.text_field("rooms.name", [x + l, y, w - l, ROW], &mut self.room_name, 40);
        y += ROW + 4.0;
        let l = label(ui, x, y, ROW, &ctx.tr("Password"));
        let pr = [x + l, y, w - l, ROW];
        ui.text_field("rooms.password", pr, &mut self.password, 32);
        if self.password.is_empty() && ui.editing_text("rooms.password").is_none() {
            ui.text_in(FontKind::Body, [pr[0] + 4.0, pr[1], pr[2] - 8.0, pr[3]], &ctx.tr("none"), colors::MUTED, Align::Left);
        }
        y += ROW + 4.0;
        // The server's limit, 8 when it says none; the Players list from 2 to it, `min(8, limit)` chosen.
        let limit = if rooms.max_players >= 2 { rooms.max_players } else { 8 };
        if limit != self.limit_seen {
            self.limit_seen = limit;
            self.max_players = limit.min(8);
        }
        let top = if self.classic { limit.min(8) } else { limit };
        let counts: Vec<u32> = (2..=top).collect();
        let labels: Vec<String> = counts.iter().map(u32::to_string).collect();
        let mut at = counts.iter().position(|&n| n == self.max_players).unwrap_or(counts.len().saturating_sub(1));
        let l = label(ui, x, y, ROW, &ctx.tr("Players"));
        if ui.select("rooms.players", [x + l, y, 60.0, ROW], &labels, &mut at, true) {
            self.max_players = counts[at];
        }
        y += ROW + 4.0;
        ui.checkbox("rooms.hidden", [x, y, w, 20.0], &ctx.tr("Hidden room"), &mut self.hidden, true);
        y += 24.0;
        // Rooms Monster Truck Madness 2 itself joins by the server's address, when the server runs its gateway.
        if rooms.classic && ui.checkbox("rooms.classic", [x, y, w, 20.0], &ctx.tr("Open to classic MTM2 players (up to 8)"), &mut self.classic, true) && self.classic {
            self.relay = false;
            self.max_players = self.max_players.min(8);
        }
        if rooms.classic {
            y += 24.0;
        }
        // A CP4 relay room, when CP4 cross-play is on and the server has relay rooms. With cross-play on a new room is a
        // CP4 room unless unticked, so CP4 players can join it (rooms.js; CP4 races only in relay rooms,
        // reply_to_kmaster_online_rooms_7.md 1e).
        if rooms.relay != self.relay_shown {
            self.relay_shown = rooms.relay;
            self.relay = rooms.relay;
            if self.relay {
                self.classic = false;
            }
        }
        if rooms.relay && ui.checkbox("rooms.relay", [x, y, w, 20.0], &ctx.tr("A CP4 room (Community Patch 4 players, experimental)"), &mut self.relay, true) && self.relay {
            self.classic = false;
        }
        if rooms.relay {
            y += 24.0;
        }
        if ui.button_sound("rooms.create", [x, y, 110.0, ROW], &ctx.tr("Create Room"), ButtonStyle::Primary, !busy, "STARTOFF") {
            let name = self.name_or_default(ctx);
            Self::net(
                ctx,
                NetRequest::CreateRoom {
                    name,
                    password: self.password.trim().to_string(),
                    max_players: self.max_players,
                    public: !self.hidden,
                    classic: self.classic && rooms.classic,
                    relay: self.relay && rooms.relay,
                },
            );
        }
        boxed[1] + boxed[3]
    }

    /// Join by code in its own box, apart from Create a room (OMC, user 2026-12-14).
    fn join_box(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, y: f32, w: f32) {
        let busy = ctx.net.busy;
        let head = ui.line_height(FontKind::PxBold(13)) + 10.0;
        section_box(ui, [x, y, w, PAD + head + ROW + PAD]);
        let (x, mut y, w) = (x + PAD, y + PAD, w - 2.0 * PAD);
        y += subheading(ui, x, y, &ctx.tr("Join by code"));
        let cr = [x, y, 70.0, ROW];
        let entered = field_entered(ui, "rooms.code", cr, &mut self.code, 6);
        self.code = self.code.to_uppercase();
        if self.code.is_empty() && ui.editing_text("rooms.code").is_none() {
            ui.text_in(FontKind::Body, [cr[0] + 4.0, cr[1], cr[2] - 8.0, cr[3]], &ctx.tr("Code"), colors::MUTED, Align::Left);
        }
        let jw = 56.0;
        let pr = [x + 76.0, y, w - 76.0 - jw - 6.0, ROW];
        ui.text_field("rooms.codepassword", pr, &mut self.code_password, 32);
        if self.code_password.is_empty() && ui.editing_text("rooms.codepassword").is_none() {
            ui.text_in(FontKind::Body, [pr[0] + 4.0, pr[1], pr[2] - 8.0, pr[3]], &ctx.tr("Password"), colors::MUTED, Align::Left);
        }
        if ui.button_sound("rooms.codejoin", [x + w - jw, y, jw, ROW], &ctx.tr("Join"), ButtonStyle::Normal, !busy, "STARTOFF") || entered {
            Self::net(ctx, NetRequest::JoinRoom { code: self.code.trim().to_uppercase(), password: self.code_password.trim().to_string() });
        }
    }

    fn list_column(&mut self, ui: &mut Ui, ctx: &mut MenuContext, x: f32, y: f32, w: f32, bottom: f32) {
        let busy = ctx.net.busy;
        section_box(ui, [x, y, w, bottom - y]);
        let (x, mut y, w, bottom) = (x + PAD, y + PAD, w - 2.0 * PAD, bottom - PAD);
        y += subheading(ui, x, y, &ctx.tr("Rooms"));
        if ui.button("rooms.refresh", [x, y, 80.0, ROW], &ctx.tr("Refresh"), ButtonStyle::Normal, !busy) {
            Self::net(ctx, NetRequest::RefreshRooms);
        }
        if ui.button("rooms.quick", [x + 86.0, y, 96.0, ROW], &ctx.tr("Quick Join"), ButtonStyle::Normal, !busy) {
            let name = self.name_or_default(ctx);
            Self::net(ctx, NetRequest::QuickJoin { name, max_players: self.max_players });
        }
        y += ROW + 6.0;
        let cols = [w * 0.38, w * 0.14, w * 0.24, w * 0.12];
        let mut cx = x;
        for (c, head) in ["Room", "Players", "Track"].iter().enumerate() {
            ui.text(FontKind::TableHead, cx + 5.0, y + 2.0, &ctx.tr(head), colors::GOLD);
            cx += cols[c];
        }
        y += ui.line_height(FontKind::TableHead) + 4.0;
        ui.fill([x, y - 1.0, w, 1.0], [0x2a, 0x32, 0x3a, 255]);
        let list = ctx.net.rooms.list.clone();
        if list.is_empty() {
            ui.text(FontKind::Px(12), x + 5.0, y + 3.0, &ctx.tr("No open rooms. Make one!"), colors::MUTED);
            return;
        }
        let h = 20.0;
        for (i, r) in list.iter().enumerate() {
            if y + h > bottom {
                break;
            }
            let f = FontKind::Px(12);
            let mut tx = x + 5.0;
            if r.locked {
                padlock(ui, tx, y + 5.0, colors::GOLD);
                tx += 11.0;
            }
            let marks = format!("{}{}{}", r.name, if r.classic { format!(" ({})", ctx.tr("Classic")) } else { String::new() }, if r.relay { format!(" ({})", ctx.tr("CP4")) } else { String::new() });
            ui.text_in(f, [tx, y, x + cols[0] - tx - 4.0, h], &marks, colors::TEXT, Align::Left);
            let mut cx = x + cols[0];
            ui.text_in(f, [cx + 5.0, y, cols[1] - 8.0, h], &format!("{}/{}", r.players, r.max_players), colors::TEXT, Align::Left);
            cx += cols[1];
            ui.text_in(f, [cx + 5.0, y, cols[2] - 8.0, h], &r.track.clone().unwrap_or_else(|| ctx.tr("Not chosen")), colors::TEXT, Align::Left);
            cx += cols[2];
            ui.text_in(f, [cx + 5.0, y, cols[3] - 6.0, h], &ctx.tr(state_text(&r.state)), colors::TEXT, Align::Left);
            let open = r.state == "lobby" && r.players < r.max_players;
            if ui.button_sound(&format!("rooms.join.{i}"), [x + w - 48.0, y + 1.0, 46.0, h - 2.0], &ctx.tr("Join"), ButtonStyle::Normal, open && !busy, "STARTOFF") {
                self.join(ctx, r);
            }
            y += h;
            ui.fill([x, y - 1.0, w, 1.0], [0x2a, 0x32, 0x3a, 255]);
        }
    }

    /// `showPrompt(t("This room has a password:"))`: the password, or None when cancelled.
    fn prompt_box(&mut self, ui: &mut Ui, strings: &omc_rules::strings::Strings) -> Option<Option<(String, String)>> {
        let (code, typed) = self.prompt.as_mut()?;
        ui.fill([0.0, 0.0, 640.0, 480.0], [0, 0, 0, 140]);
        let r = [170.0, 165.0, 300.0, 130.0];
        ui.fill(r, [0x17, 0x1c, 0x21, 250]);
        ui.frame_rect(r, [0xf2, 0xa5, 0x16, 255]);
        ui.paragraph(FontKind::Body, [r[0] + 16.0, r[1] + 14.0, r[2] - 32.0, 30.0], &strings.tr("This room has a password:"), colors::TEXT);
        let entered = field_entered(ui, "rooms.prompt", [r[0] + 16.0, r[1] + 44.0, r[2] - 32.0, ROW], typed, 32);
        let cancel = ui.button("rooms.prompt.cancel", [r[0] + r[2] - 16.0 - 188.0, r[1] + r[3] - 40.0, 90.0, 26.0], &strings.tr("Cancel"), ButtonStyle::Normal, true);
        let ok = ui.button("rooms.prompt.ok", [r[0] + r[2] - 16.0 - 90.0, r[1] + r[3] - 40.0, 90.0, 26.0], &strings.tr("OK"), ButtonStyle::Primary, true);
        if !ui.has_focus() {
            ui.request_focus("rooms.prompt");
        }
        if ok || entered {
            return Some(Some((code.clone(), typed.clone())));
        }
        if cancel {
            return Some(None);
        }
        None
    }
}

impl Screen for Rooms {
    fn ui(&mut self, ui: &mut Ui, ctx: &mut MenuContext) -> Nav {
        if ctx.net.game.is_some() {
            return Nav::Replace(Route::Multiplayer);
        }
        if !self.has_address {
            return Nav::Replace(Route::NetConnect);
        }
        let outer = ui.blocked;
        ui.blocked = outer || self.prompt.is_some();
        let out = frame(ui, ctx, &FrameSpec { title: "Online rooms", backdrop: Some("NETWORK"), current: Some(BarAction::Multi), ..Default::default() });
        if let Some(a) = out.action {
            return Nav::Bar(a);
        }
        let rooms = ctx.net.rooms.clone();
        // An invite to a room with a password (rooms.js: `err.code === "password" ? join(invite.code, true)`).
        if let Some(code) = rooms.ask_password.clone().filter(|c| self.asked.as_ref() != Some(c)) {
            self.asked = Some(code.clone());
            self.prompt = Some((code, String::new()));
        }
        if rooms.connected && ctx.now_ms - self.last_poll >= POLL_MS {
            self.last_poll = ctx.now_ms;
            Self::net(ctx, NetRequest::RefreshRooms);
        }
        let r = if out.art { CLASSIC_REGION } else { MODERN_REGION };
        if out.art { ui.fill(r, [16, 20, 28, 255]); } else { ui.panel(r); }
        let (x, mut y, w) = (r[0] + 10.0, r[1] + 8.0, r[2] - 20.0);
        // `.net-server-row`: the server's name and address, Change server at the right.
        ui.text_in(FontKind::Bold, [x, y, w - 130.0, ROW], &rooms.server_line, colors::WHITE, Align::Left);
        if ui.button_sound("rooms.change", [x + w - 120.0, y, 120.0, ROW], &ctx.tr("Change server"), ButtonStyle::Normal, true, "STARTOFF") {
            Self::net(ctx, NetRequest::ChangeServer);
        }
        y += ROW + 2.0;
        if !rooms.motd.is_empty() {
            y += ui.paragraph(FontKind::Px(12), [x, y + 2.0, w, 30.0], &rooms.motd, colors::GOLD) + 6.0;
        }
        let left_w = ((w - 12.0) / 2.3).floor();
        let bottom = r[1] + r[3] - 24.0;
        // Nothing to create, list or join until the server has answered (OMC, user 2026-12-14); the line above says
        // where it is connecting or why it is not.
        if rooms.connected {
            let create_bottom = self.create_column(ui, ctx, x, y, left_w);
            self.join_box(ui, ctx, x, create_bottom + 14.0, left_w);
            self.list_column(ui, ctx, x + left_w + 12.0, y, w - left_w - 12.0, bottom);
        }

        message(ui, x, bottom + 4.0, w, ctx.net.message.as_ref());
        ui.blocked = outer;
        match self.prompt_box(ui, ctx.strings) {
            Some(Some((code, password))) => {
                self.prompt = None;
                Self::net(ctx, NetRequest::JoinRoom { code, password });
            }
            Some(None) => self.prompt = None,
            None => {}
        }
        Nav::Stay
    }

    fn back(&mut self, _ctx: &mut MenuContext) -> bool {
        self.prompt.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::net_kit::test_support::Harness;
    use super::*;
    use crate::bitmap::net::{NetView, RoomsView};

    #[test]
    fn it_opens_the_server_or_goes_back_to_connect() {
        let mut h = Harness::new();
        let net = NetView::default();
        let (mut s, a) = h.with(&net, |ctx| Rooms::new(ctx, None));
        assert!(a.is_empty(), "no server to open");
        assert_eq!(h.frame(&mut s, &net, None, "", vec![]).0, Nav::Replace(Route::NetConnect));
        let invite = Some(("ABC123".to_string(), "localhost".to_string()));
        let (s, a) = h.with(&net, |ctx| Rooms::new(ctx, invite.clone()));
        assert_eq!(a, vec![MenuAction::Net(NetRequest::OpenServer { invite })]);
        assert_eq!(s.code, "ABC123");
    }

    #[test]
    fn the_list_is_asked_for_again_every_ten_seconds_and_a_locked_room_asks_its_password() {
        let mut h = Harness::new();
        h.data.settings.net.server_url = "localhost".into();
        let room = RoomRow { code: "LOCKED".into(), name: "R".into(), players: 1, max_players: 8, state: "lobby".into(), locked: true, ..Default::default() };
        let net = NetView { rooms: RoomsView { connected: true, max_players: 16, list: vec![room.clone()], ..Default::default() }, ..Default::default() };
        let (mut s, _) = h.with(&net, |ctx| Rooms::new(ctx, None));
        let (_, a) = h.frame(&mut s, &net, None, "", vec![]);
        assert!(!a.contains(&MenuAction::Net(NetRequest::RefreshRooms)));
        assert_eq!(s.max_players, 8, "min(8, the server's limit)");
        h.now += POLL_MS;
        let (_, a) = h.frame(&mut s, &net, None, "", vec![]);
        assert!(a.contains(&MenuAction::Net(NetRequest::RefreshRooms)));
        let ((), a) = h.with(&net, |ctx| s.join(ctx, &room));
        assert!(a.is_empty() && s.prompt.is_some(), "the password first");
        s.prompt = Some(("LOCKED".into(), "pw".into()));
        h.frame(&mut s, &net, None, "", vec![]);
        let (_, a) = h.frame(&mut s, &net, Some([409.0, 268.0]), "", vec![]);
        assert!(a.contains(&MenuAction::Net(NetRequest::JoinRoom { code: "LOCKED".into(), password: "pw".into() })), "{a:?}");
        assert!(s.prompt.is_none());
    }
}
