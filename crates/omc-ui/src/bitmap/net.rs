//! What the multiplayer screens (`screens::net_connect`, `screens::rooms`, `screens::multiplayer`) read of the
//! network game and ask of it. OpenMTM2's screens call `src/app/net.js` and its sessions directly and await their
//! promises; here the app (`openmetalcrush::net`, the port of `app/net.js`) fills a [`NetView`] before each frame and
//! carries out the [`NetRequest`]s a screen leaves in `MenuContext::actions` (`MenuAction::Net`). What a request ends
//! in (a game joined, a message for the line under the screen, a room list) comes back in a later frame's view, as a
//! promise resolving later; the app moves to the Multiplayer screen when a game is entered and back when it ends.
//!
//! The view's texts are as the screens show them (the Level, Latency and Status columns' words worked out by the app
//! from the session, `legacy-session.js` `skillText`, `latencyText`, `statusText`).

use omc_rules::chat::ChatLine;

/// The network game and the screens' state, as the app holds them (`context.net`, `context.netRooms`,
/// `context.netView`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetView {
    /// The game this player is in (`context.net`), or `None`.
    pub game: Option<LobbyView>,
    /// The Connect and room list screens' line under the cards (`say(text, error)`): the text and whether it is an
    /// error.
    pub message: Option<(String, bool)>,
    /// A request is under way (the button that asked is disabled: `busy`).
    pub busy: bool,
    /// Connect shows Classic TCP/IP rather than Online rooms (`context.netView === "classic"`), for as long as the app
    /// is open.
    pub classic_view: bool,
    /// The sessions the last classic search found (`found`).
    pub found: Vec<FoundGame>,
    /// The room servers Connect lists (`roomServerList(settings.net)`).
    pub servers: Vec<String>,
    /// The room server the room list is on (`context.netRooms`).
    pub rooms: RoomsView,
}

/// A classic game a search found (`helper.enumerate`'s sessions).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundGame {
    pub instance: String,
    pub name: String,
    pub current_players: u32,
    pub max_players: u32,
}

/// The room list screen's server (rooms.js).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RoomsView {
    /// The address typed or invited to.
    pub address: String,
    /// Still saying hello.
    pub connecting: bool,
    pub connected: bool,
    /// `"<server name> (<address>)"` once connected, else the connecting or not-connected text.
    pub server_line: String,
    /// The server's message of the day, empty for none.
    pub motd: String,
    /// The server runs the DirectPlay gateway (`features` has `classic`): Create offers rooms open to the game.
    pub classic: bool,
    /// CP4 cross-play is on and the server has relay rooms (`cp3-relay/1`): Create offers a CP4 room.
    pub relay: bool,
    /// The most players a room may have (`limits.maxPlayers`, 8 when not said).
    pub max_players: u32,
    /// The public rooms, as the last list gave them.
    pub list: Vec<RoomRow>,
    /// An invite's room wants a password: its code (rooms.js joins it again with `join(invite.code, true)`, which asks).
    pub ask_password: Option<String>,
}

/// One room of the list (`list`'s `rooms`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomRow {
    pub code: String,
    pub name: String,
    pub owner: String,
    pub players: u32,
    pub max_players: u32,
    /// The track's name, `None` when not chosen.
    pub track: Option<String>,
    /// "lobby", "loading", "racing".
    pub state: String,
    pub locked: bool,
    pub classic: bool,
    pub relay: bool,
}

/// The Multiplayer screen's game (multiplayer.js: `session.state()` and `net`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LobbyView {
    /// An online room (`state().kind === "rooms"`), else a classic game.
    pub rooms: bool,
    /// A Community Patch 4 room (`net.cp4`): its protocol has no mode to send.
    pub cp4: bool,
    /// The game's name, the screen's title (`net.name`).
    pub name: String,
    pub is_host: bool,
    pub players: Vec<PlayerRow>,
    /// The track's name, `None` when none is chosen.
    pub track: Option<String>,
    /// The Laps line's label ("Laps", or a mode's length label) and its value.
    pub length_label: String,
    pub laps: i32,
    /// -1 is Random.
    pub weather: i32,
    /// The mode's name, empty for the track's own race.
    pub mode: String,
    pub computers: i32,
    /// The room's code, padlock and classic mark (rooms only).
    pub room: Option<RoomInfo>,
    /// The chat log (`net.log`), oldest first.
    pub log: Vec<ChatLine>,
    /// Why the host cannot start yet, said in the player's words (`problemText(startProblem(...))`); `None` when it
    /// can, and for a guest.
    pub go_problem: Option<String>,
    /// This player is Ready (a guest's GO says Not Ready then).
    pub ready: bool,
    /// The track and trucks of this game that are not here (`net.missing`).
    pub missing: Vec<MissingRow>,
    /// The server runs drag weekends in this room (`canWeekend`), and the room's track is a drag strip.
    pub can_weekend: bool,
    pub drag_strip: bool,
    /// The room's drag weekend, chosen or under way.
    pub weekend: Option<WeekendView>,
}

/// The room's drag weekend as its screen and the lobby show it (net-weekend.js).
#[derive(Debug, Clone, PartialEq)]
pub struct WeekendView {
    pub weekend: omc_rules::net_weekend::NetWeekend,
    /// This player's member id.
    pub me: u32,
    /// A round is being run: the vehicles done with it.
    pub round: Option<Vec<u32>>,
    /// Who races next and is not ready (`waitingFor`).
    pub waiting: Vec<String>,
    /// The pairing watched by one who does not race (`watchedPairing`).
    pub watch: Option<usize>,
    /// Under way, and its end not looked at yet: the menus go to its screen (`followWeekend`).
    pub follow: bool,
}

/// A track or truck this install lacks, and what can be done about it (missing-dialog.js).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MissingRow {
    pub key: String,
    pub name: String,
    /// Who drives the truck, empty for a track.
    pub who: String,
    /// "Track" or "Truck", translated.
    pub kind: String,
    pub status: String,
    pub actions: Vec<MissingAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingAction {
    Download,
    Retry,
    Cancel,
    /// Add a POD of the game folder to `pod.ini`.
    SwitchOn,
    /// A page of mtm2.com in the browser.
    Open(String),
}

/// The room's line on the Multiplayer screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomInfo {
    pub code: String,
    pub locked: bool,
    pub classic: bool,
}

/// One row of the players' list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerRow {
    pub dpid: u32,
    /// The name as the bare player's name (for Send to, Mute, Remove).
    pub name: String,
    /// The Player column: the name with its marks (`(Owner)`, `(Host)`, `(Computer)`, `(Classic)`, the version).
    pub label: String,
    pub level: String,
    /// The Truck column: its name, `(not installed)` when this install lacks it.
    pub truck: String,
    pub latency: String,
    pub status: String,
    pub local: bool,
    pub computer: bool,
    /// Playing the original Monster Truck Madness 2 (the cell's title).
    pub classic_client: bool,
    pub muted: bool,
}

impl PlayerRow {
    /// Another human: they can be muted, sent to, and removed by the host.
    pub fn other_human(&self) -> bool {
        !self.local && !self.computer
    }
}

/// What a screen asks of the network game (`MenuAction::Net`).
#[derive(Debug, Clone, PartialEq)]
pub enum NetRequest {
    // ---- Connect (net-connect.js) ----
    /// Show Classic TCP/IP (true) or Online rooms (`context.netView`).
    SetView(bool),
    /// Host a classic DirectPlay game (`hostClassic`).
    HostClassic { name: String, max_players: u32, migrate_host: bool },
    /// Host a Community Patch 3 direct connect game (`hostCp3`).
    HostCp3 { port: u16 },
    /// Look for classic games at an address, or on this network when it is empty (`find`); `auto` joins the first.
    FindGames { ip: String, auto: bool },
    /// Join a game the search found (`joinClassic`).
    JoinFound { instance: String },
    /// Join a direct connect host (`joinCp3`).
    JoinCp3 { ip: String, port: u16 },
    /// Browse a room server's rooms (`browseServer`): kept as the server and among the recent ones, then the list.
    BrowseRooms { address: String },
    /// The Connect screen's line (`say`), from a screen's own check.
    Say { text: String, error: bool },

    // ---- The room list (rooms.js) ----
    /// Connect to the room server the settings (or an invite) name, and list its rooms; with an invite's code, join it.
    OpenServer { invite: Option<(String, String)> },
    RefreshRooms,
    /// The fullest open room, or a new one with this name and size (`quickButton`).
    QuickJoin { name: String, max_players: u32 },
    CreateRoom { name: String, password: String, max_players: u32, public: bool, classic: bool, relay: bool },
    JoinRoom { code: String, password: String },
    /// Close the server and go back to Connect (`change`).
    ChangeServer,

    // ---- The game (multiplayer.js) ----
    /// The host's track, laps and weather from the Races screen (`applyRaceConfig`).
    ApplyRaceConfig,
    /// A line to everyone, or privately to a player (`session.chat(text, to)`).
    Chat { text: String, to: Option<u32>, priority: bool },
    /// GO: the host starts, a guest is Ready or not (`netGo`).
    Go,
    /// Leave the game (`leaveNet`): to the room list from a room, to Connect from a classic game.
    Disconnect,
    Kick { dpid: u32 },
    Mute { name: String, on: bool },
    /// A button of a missing file's row (`MissingRow`).
    Missing { key: String, action: MissingAction },
    /// The owner's computer opponents (`setComputers`).
    SetComputers(i32),
    /// The owner's drag weekend for the room: the field it is filled to, or `None` for none (`setWeekend`).
    SetWeekend(Option<usize>),

    // ---- The room's drag weekend (net-weekend.js) ----
    /// Ready for the next pass or not, with the lane picked (0 left, 1 right, -1 none).
    WeekendReady { ready: bool, lane: i32 },
    /// The owner starts the round (`startWeekendRound`).
    WeekendStart { lane: i32 },
    /// The owner ends the weekend: back to the lobby for everybody.
    WeekendEnd,
    /// The pairing to watch, `None` for nothing (`net.watch`).
    WeekendWatch(Option<usize>),
    /// The final order was looked at (`net.weekendSeen`).
    WeekendSeen,
    /// The invite link copied (`inviteLink`), or shown when the clipboard cannot take it.
    CopyInvite,
}
