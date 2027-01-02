//! The network game the app is in, kept while the player moves between screens and races, ported from OpenMTM2
//! `src/app/net.js` (docs/MULTIPLAYER.md): the session, its chat log and notices, the room server, the classic games,
//! and what happens when the host starts a race or the game ends.
//!
//! ```text
//!     context.net      = { kind: "classic" | "rooms", session, transport, log, name, catalog }   ->  Net::game
//!     context.netRooms = { server, typed }                                                    ->  Net::rooms
//!     context.netHelper (the desktop helper)                                                   ->  Net::classic
//! ```
//!
//! OpenMetalCrush is native, so the classic games need no helper: `classicHelper` and its pairing are gone, and the
//! helper's operations are omc-net's `classic::ClassicNet`. Where the JavaScript awaits a promise, a request here is
//! an [`Op`] polled each frame (`Net::update`); what it ends in is the screens' [`NetView`] and the app's [`NetOut`]s
//! (a screen to go to, a message, a race to start). The screens ask through `NetRequest`s
//! (`omc_ui::bitmap::net`), carried out by [`Net::request`].
//!
//! The client name in the room server's hello is the product's (`product::NAME`), where OpenMTM2 sends "OpenMTM2".

use crate::lobby_missing::LobbyMissing;
use omc_assets::pod_set::PodSet;
use omc_net::classic::{ClassicNet, ClassicOptions, ClassicTransport, Pending, SessionInfo};
use omc_net::game::{GameEvent, GameState, NetGame, RaceNews};
use omc_net::legacy_session::{self, LegacyOptions, LegacySession};
use omc_net::relay_transport::RelayTransport;
use omc_net::room_session::{Computer, CrcAnswer, RoomMe, RoomSession, TrackLibrary, WheelsRule};
use omc_net::room_transport::{connect_rooms, parse_room, parse_rooms, CreateRoom, HelloInfo, RoomClient, RoomError, RoomOptions, Subscription};
use omc_net::transport::{PeerId, Transport, TransportEvent};
use omc_rules::catalog::Catalog;
use omc_rules::chat::{chat_settings, is_muted, set_muted, ChatLine};
use omc_rules::lobby_missing::{missing_content, Seat};
use omc_rules::settings::{NetSettings, Settings};
use omc_rules::truck_files::listed_truck;
use omc_ui::bitmap::context::{NetEntrant, NetRaceParams, RaceRequest};
use omc_ui::bitmap::menus::Route;
use omc_ui::bitmap::net::{FoundGame, LobbyView, NetRequest, NetView, PlayerRow, RoomInfo, RoomRow};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex, RwLock};

/// The chat pane keeps this many lines (the game's in-race buffer holds 20) (`LOG_LINES`).
pub const LOG_LINES: usize = 60;

/// The game's default session name, `<<1>>'s Truckin' Game` (`sessionName`).
pub fn session_name(driver: &str) -> String {
    format!("{driver}'s Truckin' Game")
}

/// The room servers every player is offered first, before the ones they have used (`DEFAULT_ROOM_SERVERS`).
pub const DEFAULT_ROOM_SERVERS: [&str; 2] = ["multiplayer.openmtm2.workers.dev", "localhost"];
/// How many servers a player has used are remembered (`RECENT_ROOM_SERVERS`).
pub const RECENT_ROOM_SERVERS: usize = 8;

fn same_server(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The servers the Connect screen lists: the defaults, then the ones used before (newest first), each once
/// (`roomServerList`).
pub fn room_server_list(net: &NetSettings) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    for address in DEFAULT_ROOM_SERVERS.iter().map(|s| s.to_string()).chain(net.recent_servers.iter().cloned()) {
        if !address.trim().is_empty() && !list.iter().any(|known| same_server(known, &address)) {
            list.push(address.trim().to_string());
        }
    }
    list
}

/// `recentServers` with `address` put first (a default server is not repeated there) (`rememberServer`).
pub fn remember_server(recent: &[String], address: &str) -> Vec<String> {
    let value = address.trim();
    let kept: Vec<String> = recent.iter().filter(|known| !same_server(known, value)).cloned().collect();
    if value.is_empty() || DEFAULT_ROOM_SERVERS.iter().any(|d| same_server(d, value)) {
        return kept.into_iter().take(RECENT_ROOM_SERVERS).collect();
    }
    std::iter::once(value.to_string()).chain(kept).take(RECENT_ROOM_SERVERS).collect()
}

/// Whether this player turned on CP4 cross-play (relay rooms) (`crossPlay`).
pub fn cross_play(settings: &Settings) -> bool {
    settings.net.cp4_cross_play
}

/// Whether `file` is one of this install's trucks, hidden ones left out; the other one of a .TRK and .TR2 pair counts
/// (`catalogHasTruck`).
pub fn catalog_has_truck(catalog: &Catalog, file: &str) -> bool {
    listed_truck(catalog.trucks.iter().filter(|t| !t.hidden), file).is_some()
}

/// An argument of a [`Problem`]: plain text, or a tag to translate (a mode's name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Text(String),
    Tag(String),
}

/// Why the host cannot start yet (`startProblem`'s `{ text, args }`): `text` a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub text: &'static str,
    pub args: Vec<Arg>,
}

/// Why the host cannot start yet, or `None` (`startProblem`). In order: no track; a player without the track; a
/// player whose truck is not installed on the host's machine, unless Options, Multiplayer allows that; a mode that needs
/// more trucks; a player not Ready.
pub fn start_problem(st: &GameState, has_truck: &dyn Fn(&str) -> bool, allow_missing_trucks: bool, drag: bool) -> Option<Problem> {
    if st.game.track.is_none() {
        return Some(Problem { text: "Choose a track on the Races screen first.", args: vec![] });
    }
    let guests: Vec<_> = st.players.iter().filter(|p| !p.local && !p.computer).collect();
    let lacking: Vec<&str> = guests.iter().filter(|p| p.missing_track).map(|p| p.name.as_str()).collect();
    if !lacking.is_empty() {
        return Some(Problem { text: "Without the track: <<1>>. Choose a track everyone has.", args: vec![Arg::Text(lacking.join(", "))] });
    }
    if !allow_missing_trucks {
        let odd: Vec<String> = guests.iter().filter(|p| !p.truck.is_empty() && !has_truck(&p.truck)).map(|p| format!("{} ({})", p.name, p.truck)).collect();
        if !odd.is_empty() {
            return Some(Problem { text: "Trucks not installed here: <<1>>. They must choose another, or Options, Multiplayer can allow it.", args: vec![Arg::Text(odd.join(", "))] });
        }
    }
    // A drag weekend chosen for the room (`net_weekend`); `drag`: its track is a drag strip.
    if let Some(w) = st.weekend.as_ref().and_then(omc_rules::net_weekend::NetWeekend::from_value) {
        if !drag {
            return Some(Problem { text: "A drag weekend needs a drag strip.", args: vec![] });
        }
        if omc_rules::net_weekend::weekend_field(st.players.len(), w.fill) < 2 {
            return Some(Problem { text: "A drag weekend needs two trucks at least: wait for players or add computer trucks.", args: vec![] });
        }
        return (!st.can_start).then(|| Problem { text: "Every player must be Ready.", args: vec![] });
    }
    // A mode that needs more trucks (Tag, Hockey: two at least) waits for players or computer trucks, as offline.
    if let Some(min) = min_entrants(&st.game.mode) {
        let field = st.players.len() as i32 + st.game.computers.max(0);
        if field < min {
            let name = omc_rules::extension_settings::extension_by_id(&st.game.mode).map_or(st.game.mode.clone(), |e| e.name.to_string());
            return Some(Problem { text: "<<1>> needs <<2>> trucks at least: wait for players or add computer trucks.", args: vec![Arg::Tag(name), Arg::Text(min.to_string())] });
        }
    }
    if !st.can_start {
        return Some(Problem { text: "Every player must be Ready.", args: vec![] });
    }
    None
}

/// The trucks an extension mode needs at least (`extension.minEntrants`).
fn min_entrants(mode: &str) -> Option<i32> {
    omc_rules::extensions::extension_by_id(mode).and_then(|e| e.min_entrants).map(|m| m as i32)
}

/// A [`Problem`] said in the player's words (`problemText`): a [`Arg::Tag`] is translated too.
pub fn problem_text(t: &dyn Fn(&str, &[String]) -> String, problem: &Problem) -> String {
    let args: Vec<String> = problem.args.iter().map(|a| match a {
        Arg::Text(s) => s.clone(),
        Arg::Tag(tag) => t(tag, &[]),
    }).collect();
    t(problem.text, &args)
}

/// The invite link to a room (`inviteLink`): OpenMTM2's page with `?room=CODE&server=address`, which opens the browser
/// game straight into the room; OpenMetalCrush takes the same link with `--invite`.
pub fn invite_link(code: &str, server: Option<&str>) -> String {
    let mut url = url::Url::parse("https://juanputrerasm.github.io/OpenMTM2/").expect("the page's address");
    url.query_pairs_mut().append_pair("room", code);
    if let Some(s) = server.filter(|s| !s.is_empty()) {
        url.query_pairs_mut().append_pair("server", s);
    }
    url.to_string()
}

/// The computer drivers the room's owner brings: `n` of them, each with a truck from this install (`pickComputers`).
pub fn pick_computers(catalog: &Catalog, settings: &Settings, n: i32, random: &mut dyn FnMut() -> f64) -> Vec<Computer> {
    let trucks: Vec<&str> = catalog.trucks.iter().filter(|t| !t.hidden).map(|t| t.file.as_str()).collect();
    if trucks.is_empty() || n <= 0 {
        return Vec::new();
    }
    let names = omc_rules::race_setup::cpu_names(&settings.ai_names.iter().map(|n| Some(n.clone())).collect::<Vec<_>>());
    (0..n as usize)
        .map(|i| Computer { name: names[i % names.len()].clone(), truck: trucks[((random() * trucks.len() as f64).floor() as usize).min(trucks.len() - 1)].to_string(), truck_crc: None })
        .collect()
}

// ---- The track checksums (worker/asset-worker.js `trackChecksum`) ----

#[derive(Clone)]
enum Sum {
    Working,
    Done(Option<u32>),
}

/// The archives as they are mounted now: the tracks in them, and each archive's checksum, worked out once on a thread of
/// its own and kept by the archive's name (`trackChecksums`).
#[derive(Default)]
struct Archives {
    vfs: Option<PodSet>,
    /// The catalogue's track files, upper case.
    tracks: HashSet<String>,
    sums: Mutex<HashMap<String, Sum>>,
}

/// The archives, shared with the session, which goes on when they are mounted again (`set`).
#[derive(Clone, Default)]
pub struct TrackSums(Arc<RwLock<Arc<Archives>>>);

impl TrackSums {
    fn set(&self, vfs: Option<PodSet>, catalog: &Catalog) {
        let tracks = catalog.tracks.iter().map(|t| t.file.to_uppercase()).collect();
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(Archives { vfs, tracks, sums: Default::default() });
    }

    fn now(&self) -> Arc<Archives> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn has_track(&self, sit: &str) -> bool {
        self.now().tracks.contains(&sit.to_uppercase())
    }

    /// `Archives::answer` of the archives mounted now.
    pub fn answer(&self, sit: &str) -> CrcAnswer {
        self.now().answer(sit)
    }

    /// The same, waited for (the classic session's `trackCrc`, which this port calls plainly).
    pub fn wait(&self, sit: &str) -> Option<u32> {
        loop {
            match self.answer(sit) {
                CrcAnswer::Ready(c) => return Some(c as u32),
                CrcAnswer::Failed => return None,
                CrcAnswer::Pending => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
    }
}

impl Archives {
    /// The archive that holds `WORLD\<sit>`, and whether it can be read whole.
    fn mount_of(&self, sit: &str) -> Option<String> {
        let hit = self.vfs.as_ref()?.find(&format!("WORLD\\{}", sit.to_uppercase()))?;
        Some(hit.mount.name.clone())
    }

    fn work(&self, mount: &str) -> Option<u32> {
        let vfs = self.vfs.as_ref()?;
        let m = vfs.all_mounts().find(|m| m.name == mount)?;
        let mut crc = mtmnet::track_crc::crc_start();
        m.source.for_each_chunk(&mut |b| crc = mtmnet::track_crc::crc_update(crc, b)).ok()?;
        Some(crc)
    }

    /// The checksum of the POD that holds the track, `Pending` while it is worked out on another thread; `Failed` when
    /// the track is not mounted from a file (-1 in OpenMTM2).
    fn answer(self: &Arc<Self>, sit: &str) -> CrcAnswer {
        let Some(mount) = self.mount_of(sit) else { return CrcAnswer::Ready(-1) };
        let mut sums = self.sums.lock().unwrap_or_else(|e| e.into_inner());
        match sums.get(&mount).cloned() {
            Some(Sum::Done(Some(c))) => CrcAnswer::Ready(i64::from(c)),
            Some(Sum::Done(None)) => CrcAnswer::Failed,
            Some(Sum::Working) => CrcAnswer::Pending,
            None => {
                sums.insert(mount.clone(), Sum::Working);
                let me = self.clone();
                std::thread::spawn(move || {
                    let got = me.work(&mount);
                    me.sums.lock().unwrap_or_else(|e| e.into_inner()).insert(mount, Sum::Done(got));
                });
                CrcAnswer::Pending
            }
        }
    }
}

/// The room session's `hasTrack` and `trackCrc`.
struct Library(TrackSums);

impl TrackLibrary for Library {
    fn has_track(&self, sit: &str) -> bool {
        self.0.has_track(sit)
    }
    fn track_crc(&mut self, sit: &str) -> CrcAnswer {
        self.0.answer(sit)
    }
}

/// A relay room's transport whose `close()` also tells the server the player left (`attachRoom`'s
/// `transport.close = () => { close(); server.request("leave") }`).
struct LeavingRelay {
    relay: RelayTransport,
    server: RoomClient,
}

impl Transport for LeavingRelay {
    fn self_id(&self) -> PeerId {
        self.relay.self_id()
    }
    fn peers(&self) -> Vec<PeerId> {
        self.relay.peers()
    }
    fn host(&self) -> Option<PeerId> {
        Transport::host(&self.relay)
    }
    fn send(&mut self, to: Option<PeerId>, bytes: &[u8], reliable: bool) {
        self.relay.send(to, bytes, reliable)
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        self.relay.poll()
    }
    fn close(&mut self) {
        self.relay.close();
        self.server.request("leave", serde_json::json!({}));
    }
}

// ---- Who this player is ----

/// What the app gives the network game each call: the player's settings, driver, the catalogue and the archives.
pub struct Env<'a> {
    pub settings: &'a Settings,
    pub driver: &'a omc_rules::profile::Driver,
    pub catalog: &'a Catalog,
    /// The race config the Races screen keeps (`context.raceConfig`).
    pub race_config: Option<&'a omc_ui::bitmap::context::RaceConfig>,
    /// Translates a tag with its arguments (`context.t`).
    pub t: &'a dyn Fn(&str, &[String]) -> String,
    /// A random number in [0, 1).
    pub random: &'a mut dyn FnMut() -> f64,
}

/// `whoAmI`: name, truck and skill, from the current driver and the race settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    pub name: String,
    pub truck: String,
    pub skill: i32,
}

fn who_am_i(env: &Env) -> Me {
    let shown: Vec<&str> = env.catalog.trucks.iter().filter(|t| !t.hidden).map(|t| t.file.as_str()).collect();
    let last = env.driver.last_truck.as_deref().and_then(|f| listed_truck(env.catalog.trucks.iter().filter(|t| !t.hidden), f)).map(|t| t.file.as_str());
    let truck = last.or(shown.first().copied()).map(|f| f.to_string()).unwrap_or_default();
    Me { name: env.driver.name.clone(), truck, skill: env.settings.difficulty as i32 }
}

// ---- The app's side ----

/// What the app must do after a frame of the network game.
#[derive(Debug, Clone, PartialEq)]
pub enum NetOut {
    /// A screen, in place of the current one (`router.go(..., { replace: true })`).
    Go(Route),
    /// A message over the screen (`showAlert`).
    Alert(String),
    /// The race the host started (`startNetRace`'s `router.go("race", ...)`).
    StartRace(Box<RaceRequest>),
    /// `pod.ini` changed: the archives and the catalogue read again.
    Remount,
    /// Text for the clipboard (the invite link), with the notice to add when it is there.
    Copy(String),
}

/// `context.net`: the game this player is in.
pub struct GameCtx {
    /// "rooms" or "classic".
    pub rooms: bool,
    pub session: NetGame,
    /// The chat pane's lines, oldest first, at most [`LOG_LINES`].
    pub log: Vec<ChatLine>,
    /// How many lines were ever added, so the race chat takes each new one once.
    pub lines_added: u64,
    /// The game's name (the transport's or the room's).
    pub name: String,
    /// Who sent the last private line, for a reply (/r, the race chat's Reply channel) (`lastPrivate`).
    pub last_private: Option<(u32, String)>,
    /// A CP4 relay room: its races play the trucks back as CP4 does.
    pub cp4: bool,
    /// A CP4 relay room as it was entered (`net.room`): the classic session it runs knows no room, so the Multiplayer
    /// screen shows its code and invite from here.
    pub relay_room: Option<omc_net::game::GameRoom>,
    /// The race link's news, kept for the race (its "event", "waiting", "hostEnded", the barriers' answers), and a
    /// Parallel race's penalties (`"penalty"`).
    pub race_news: Vec<RaceNews>,
    pub penalties: Vec<(i32, u32)>,
    /// The room's drag weekend here (`net_weekend`).
    pub(crate) weekend: crate::net_weekend::Following,
}

impl GameCtx {
    /// The room this game is in, or `None` for a classic game (`netRoom`): the room session's own, or a CP4 relay
    /// room's as it was entered.
    pub fn net_room(&self) -> Option<omc_net::game::GameRoom> {
        self.session.state().room.or_else(|| self.relay_room.clone())
    }

    fn say(&mut self, line: ChatLine) {
        self.log.push(line);
        self.lines_added += 1;
        if self.log.len() > LOG_LINES {
            let n = self.log.len() - LOG_LINES;
            self.log.drain(..n);
        }
    }

    /// The lines added after `seen` lines were taken, and the count now.
    pub fn lines_since(&self, seen: u64) -> (Vec<ChatLine>, u64) {
        let new = (self.lines_added.saturating_sub(seen) as usize).min(self.log.len());
        (self.log[self.log.len() - new..].to_vec(), self.lines_added)
    }
}

/// `context.netRooms`: the room server, connected once (again when the address changes or the connection dropped).
struct RoomsHolder {
    server: RoomClient,
    events: Subscription,
    typed: String,
    info: Option<HelloInfo>,
    failed: Option<String>,
}

/// A request under way (the JavaScript's awaited promise).
enum Op {
    Classic { pending: Pending<ClassicTransport>, me: Me },
    Enumerate { pending: Pending<Vec<SessionInfo>>, auto: bool },
    /// `listRooms`; `quick` the Quick Join that asked for it: `(name, max players)`.
    List { id: u32, quick: Option<(String, u32)> },
    /// `createRoom` / `joinRoom`: the request, the subscription made before it, who this player is; `invite` a join
    /// from an invite link (asked for its password when it has one).
    Enter { id: u32, events: Subscription, me: Me, invite: Option<String> },
}

/// What the hidden harness reports of the races (`net_test`): races run, states sent, the others' states heard by
/// vehicle with the last position, the other events' kinds.
#[derive(Debug, Clone, Default)]
pub struct NetStats {
    pub races: u32,
    pub states_sent: u32,
    pub states_heard: std::collections::BTreeMap<u32, u32>,
    pub last_heard: std::collections::BTreeMap<u32, [f64; 3]>,
    pub events_heard: Vec<String>,
    /// An extension race's owner states taken (in this machine's truck order), and the last one.
    pub mode_states: u32,
    pub last_mode: Option<Value>,
    /// Another machine's trucks in a mode judged where each is driven (Combat, Deathmatch), taken, and the last.
    pub own_states: u32,
    pub last_own: Option<Value>,
}

/// The network game, the room server and the classic games, as the app keeps them.
pub struct Net {
    pub stats: NetStats,
    pub game: Option<GameCtx>,
    rooms: Option<RoomsHolder>,
    classic: Option<ClassicNet>,
    ops: Vec<Op>,
    pub view: NetView,
    out: Vec<NetOut>,
    sums: TrackSums,
    /// The track and trucks of the game that are not here (lobby-missing.js).
    missing: LobbyMissing,
    /// The rooms screen is waiting to connect (`await roomServer`), then to list, or to join an invite's code.
    pending_invite: Option<String>,
    listing_after_connect: bool,
}

impl Default for Net {
    fn default() -> Self {
        Net::new()
    }
}

/// The wall clock in ms (`Date.now()`), the room client's.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

impl Net {
    /// `OMC_SHOT_NET_CLASSIC` (a dev switch for the hidden menu pictures) opens Multiplayer on Classic TCP/IP.
    pub fn new() -> Net {
        Net {
            stats: NetStats::default(),
            game: None,
            rooms: None,
            classic: None,
            ops: Vec::new(),
            view: NetView { classic_view: std::env::var_os("OMC_SHOT_NET_CLASSIC").is_some(), ..NetView::default() },
            out: Vec::new(),
            sums: TrackSums::default(),
            missing: LobbyMissing::default(),
            pending_invite: None,
            listing_after_connect: false,
        }
    }

    /// The archives were mounted (at start, after the POD manager, after the lobby installed something): the checksums
    /// are worked out again, and a guest who lacked the track says when it is here now.
    pub fn set_archives(&mut self, vfs: Option<PodSet>, catalog: &Catalog) {
        self.sums.set(vfs, catalog);
        self.missing.archives_changed();
        if let Some(g) = self.game.as_mut() {
            g.session.recheck_track();
        }
    }

    /// The menus' turn at the files this game lacks (`net.missing`): what is missing now, and the downloads.
    pub fn missing_frame(&mut self, env: &Env) {
        let missing = self.game.as_ref().map(|g| {
            let st = g.session.state();
            let seats: Vec<Seat> = st.players.iter().map(|p| Seat { name: &p.name, truck: &p.truck, local: p.local, computer: p.computer }).collect();
            let track = st.game.track.as_ref().map(|(sit, name)| (sit.as_str(), name.as_str(), st.game.host_track_crc));
            missing_content(track, &seats, &|sit| self.sums.has_track(sit), &|file| catalog_has_truck(env.catalog, file))
        });
        if self.missing.frame(missing.unwrap_or_default(), &crate::game_folder::game_folder(&env.settings.mounts)) {
            self.out.push(NetOut::Remount);
        }
    }

    /// What the app must do now.
    pub fn take_out(&mut self) -> Vec<NetOut> {
        std::mem::take(&mut self.out)
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        self.view.message = if text.is_empty() { None } else { Some((text, error)) };
    }

    fn busy(&mut self) {
        self.view.busy = !self.ops.is_empty();
    }

    fn classic_net(&mut self) -> &ClassicNet {
        self.classic.get_or_insert_with(|| ClassicNet::new(ClassicOptions::default()))
    }

    // ---- The requests the screens make ----

    /// A screen's request (`NetRequest`), with the app's state at hand.
    pub fn request(&mut self, r: NetRequest, env: &mut Env, settings: &mut Settings) {
        match r {
            NetRequest::SetView(classic) => {
                self.view.classic_view = classic;
                self.say("", false);
            }
            NetRequest::Say { text, error } => self.say(text, error),
            NetRequest::HostClassic { name, max_players, migrate_host } => {
                self.say((env.t)("Hosting…", &[]), false);
                let me = who_am_i(env);
                let name = if name.trim().is_empty() { session_name(&me.name) } else { name.trim().to_string() };
                let pending = self.classic_net().host(&name, &me.name, max_players, migrate_host);
                self.ops.push(Op::Classic { pending, me });
            }
            NetRequest::HostCp3 { port } => {
                self.say((env.t)("Hosting…", &[]), false);
                settings.net.cp3_port = port;
                let me = who_am_i(env);
                let pending = self.classic_net().host_cp3(&me.name, Some(port));
                self.ops.push(Op::Classic { pending, me });
            }
            NetRequest::JoinCp3 { ip, port } => {
                let ip = ip.trim().to_string();
                if ip.is_empty() {
                    self.say((env.t)("Type the host's IP address.", &[]), true);
                    return;
                }
                settings.net.last_host = ip.clone();
                settings.net.cp3_port = port;
                self.say((env.t)("Joining <<1>>…", &[format!("{ip}:{port}")]), false);
                let me = who_am_i(env);
                let pending = self.classic_net().join_cp3(&ip, Some(port), &me.name);
                self.ops.push(Op::Classic { pending, me });
            }
            NetRequest::FindGames { ip, auto } => {
                let ip = ip.trim().to_string();
                settings.net.last_host = ip.clone();
                let addr = if ip.is_empty() {
                    None
                } else {
                    match ip.parse::<Ipv4Addr>() {
                        Ok(a) => Some(a),
                        Err(_) => {
                            self.say((env.t)("Type the host's IP address.", &[]), true);
                            return;
                        }
                    }
                };
                self.say(if ip.is_empty() { (env.t)("Looking for games on this network…", &[]) } else { (env.t)("Looking for games at <<1>>…", std::slice::from_ref(&ip)) }, false);
                let pending = self.classic_net().enumerate(addr, 1500, false);
                self.ops.push(Op::Enumerate { pending, auto });
            }
            NetRequest::JoinFound { instance } => self.join_found(&instance, env),
            NetRequest::BrowseRooms { address } => {
                let address = address.trim().to_string();
                if address.is_empty() {
                    self.say((env.t)("Type a room server's address.", &[]), true);
                    return;
                }
                settings.net.recent_servers = remember_server(&settings.net.recent_servers, &address);
                settings.net.server_url = address;
                self.say("", false);
                self.out.push(NetOut::Go(Route::Rooms { invite: None }));
            }
            NetRequest::OpenServer { invite } => {
                let address = invite.as_ref().map(|(_, s)| s.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| settings.net.server_url.clone());
                if address.is_empty() {
                    self.out.push(NetOut::Go(Route::NetConnect));
                    return;
                }
                self.say("", false);
                self.view.rooms.list.clear();
                self.room_server(&address, env);
                if let Some((code, server)) = invite {
                    // The invite's server is kept as the player's (rooms.js, once connected).
                    if !server.is_empty() && settings.net.server_url != server {
                        settings.net.recent_servers = remember_server(&settings.net.recent_servers, &server);
                        settings.net.server_url = server;
                    }
                    self.pending_invite = Some(code);
                }
                self.listing_after_connect = true;
            }
            NetRequest::RefreshRooms => self.list_rooms(None),
            NetRequest::QuickJoin { name, max_players } => self.list_rooms(Some((name, max_players))),
            NetRequest::CreateRoom { name, password, max_players, public, classic, relay } => {
                self.say((env.t)("Making the room…", &[]), false);
                let mut c = CreateRoom::new(name);
                c.password = password;
                c.max_players = max_players;
                c.public = public;
                c.classic = classic;
                self.create_room(c, relay, env);
            }
            NetRequest::JoinRoom { code, password } => {
                self.view.rooms.ask_password = None;
                self.say((env.t)("Joining <<1>>…", &[code.trim().to_uppercase()]), false);
                self.join_room(&code, &password, None, env);
            }
            NetRequest::ChangeServer => {
                if let Some(r) = self.rooms.take() {
                    r.server.close();
                }
                self.out.push(NetOut::Go(Route::NetConnect));
            }
            NetRequest::ApplyRaceConfig => self.apply_race_config(env),
            NetRequest::Chat { text, to, priority } => {
                let text = text.trim().to_string();
                if let (false, Some(g)) = (text.is_empty(), self.game.as_mut()) {
                    if priority { g.session.priority_chat(&text, to); } else { g.session.chat(&text, to); }
                }
            }
            NetRequest::Go => {
                if let Some(e) = self.net_go(env) {
                    if let Some(g) = self.game.as_mut() {
                        g.say(ChatLine::notice(e));
                    }
                }
            }
            NetRequest::Disconnect => {
                let rooms = self.game.as_ref().is_some_and(|g| g.rooms);
                self.leave_net();
                // Out of a room, back to the server's list; out of a classic game, to Connect.
                let alive = self.rooms.as_ref().is_some_and(|r| r.server.alive());
                self.out.push(NetOut::Go(if rooms && alive { Route::Rooms { invite: None } } else { Route::NetConnect }));
            }
            NetRequest::Kick { dpid } => {
                if let Some(g) = self.game.as_mut() {
                    let _ = g.session.kick(dpid);
                }
            }
            NetRequest::Mute { name, on } => {
                settings.net.muted = set_muted(&chat_settings(&settings.net).muted, &name, on);
                if let Some(g) = self.game.as_mut() {
                    g.say(ChatLine::notice((env.t)(if on { "<<1>> is muted." } else { "<<1>> is no longer muted." }, &[name])));
                }
            }
            NetRequest::Missing { key, action } => self.missing.act(&key, &action, &crate::game_folder::game_folder(&settings.mounts)),
            NetRequest::SetComputers(n) => {
                if let Some(g) = self.game.as_mut() {
                    let _ = g.session.set_computers(n);
                }
            }
            NetRequest::SetWeekend(fill) => {
                if let Some(g) = self.game.as_mut() {
                    let _ = g.session.set_weekend(fill.map(|n| omc_rules::net_weekend::NetWeekend::chosen(n).to_value()));
                }
            }
            NetRequest::WeekendReady { ready, lane } => {
                if let Some(g) = self.game.as_mut() {
                    g.session.set_ready_in(ready, lane);
                }
            }
            NetRequest::WeekendStart { lane } => {
                if let Some(g) = self.game.as_mut() {
                    g.session.set_ready_in(true, lane);
                    crate::net_weekend::start_round(g, env);
                }
            }
            NetRequest::WeekendEnd => {
                if let Some(g) = self.game.as_mut() {
                    let _ = g.session.set_weekend(None);
                }
            }
            NetRequest::WeekendWatch(pair) => {
                if let Some(g) = self.game.as_mut() {
                    g.weekend.watch = Some(pair);
                }
            }
            NetRequest::WeekendSeen => {
                if let Some(g) = self.game.as_mut() {
                    g.weekend.seen = true;
                }
            }
            NetRequest::CopyInvite => {
                let code = self.game.as_ref().and_then(|g| g.net_room().map(|r| r.code));
                if let Some(code) = code {
                    let typed = self.rooms.as_ref().map(|r| r.typed.clone());
                    self.out.push(NetOut::Copy(invite_link(&code, typed.as_deref())));
                    if let Some(g) = self.game.as_mut() {
                        g.say(ChatLine::notice((env.t)("Invite link copied.", &[])));
                    }
                }
            }
        }
        self.busy();
    }

    fn join_found(&mut self, instance: &str, env: &mut Env) {
        let name = self.view.found.iter().find(|f| f.instance == instance).map(|f| f.name.clone()).unwrap_or_default();
        self.say((env.t)("Joining <<1>>…", &[name]), false);
        let me = who_am_i(env);
        let pending = self.classic_net().join(instance, &me.name, "");
        self.ops.push(Op::Classic { pending, me });
    }

    // ---- Online rooms ----

    /// `roomServer(context, url)`: the server at `url`, connected once (again when the address or the capabilities
    /// changed, or the connection dropped).
    fn room_server(&mut self, url: &str, env: &Env) {
        // OpenMTM2 races by the room protocol in ordinary rooms (`room-race/1`); CP4 cross-play also declares the relay
        // capability, so CP4's relay rooms can be joined and made.
        let caps: Vec<String> = if cross_play(env.settings) { vec![mtmnet::room::caps::CP3_RELAY.into(), mtmnet::room::caps::ROOM_RACE.into()] } else { vec![mtmnet::room::caps::ROOM_RACE.into()] };
        if let Some(h) = &self.rooms {
            if (h.server.alive() || h.info.is_none() && h.failed.is_none()) && h.typed == url && h.server.caps().len() == caps.len() {
                self.show_server(env);
                return;
            }
            h.server.close();
        }
        self.rooms = None;
        let me = who_am_i(env);
        let mut o = RoomOptions::new(url, me.name, crate::product::NAME);
        o.caps = caps;
        self.view.rooms = omc_ui::bitmap::net::RoomsView { address: url.to_string(), connecting: true, max_players: 8, ..Default::default() };
        self.view.rooms.server_line = (env.t)("Connecting to <<1>>…", &[url.to_string()]);
        match connect_rooms(o) {
            Ok((server, events)) => self.rooms = Some(RoomsHolder { server, events, typed: url.to_string(), info: None, failed: None }),
            Err(e) => {
                self.view.rooms.connecting = false;
                self.view.rooms.server_line = (env.t)("Not connected to <<1>>.", &[url.to_string()]);
                self.say((env.t)(&e.to_string(), &[]), true);
            }
        }
    }

    /// The rooms screen's server line, MOTD and Create's choices from `hello`'s answer.
    fn show_server(&mut self, env: &Env) {
        let Some(h) = &self.rooms else { return };
        let Some(info) = h.info.clone() else { return };
        let host = h.server.url().trim_start_matches("wss://").trim_start_matches("ws://").trim_end_matches("/play").to_string();
        let r = &mut self.view.rooms;
        r.connecting = false;
        r.connected = true;
        r.server_line = format!("{} ({host})", info.server_name);
        r.motd = info.motd.clone();
        r.classic = info.has_feature("classic");
        r.relay = cross_play(env.settings) && info.has_feature(mtmnet::room::caps::CP3_RELAY);
        r.max_players = info.limits.get("maxPlayers").and_then(Value::as_u64).map_or(8, |v| v as u32).max(2);
    }

    /// `listRooms`, for the list or a Quick Join.
    fn list_rooms(&mut self, quick: Option<(String, u32)>) {
        let Some(h) = &self.rooms else { return };
        if !h.server.alive() {
            return;
        }
        let id = h.server.list();
        self.ops.push(Op::List { id, quick });
    }

    /// `createRoom`: with the relay capability declared the server makes a relay room unless told otherwise.
    fn create_room(&mut self, mut c: CreateRoom, relay: bool, env: &mut Env) {
        let Some(h) = &self.rooms else { return };
        if h.server.caps().iter().any(|c| c == mtmnet::room::caps::CP3_RELAY) {
            c.relay = Some(relay && !c.classic);
        }
        let events = h.server.subscribe();
        let id = h.server.create(&c);
        self.ops.push(Op::Enter { id, events, me: who_am_i(env), invite: None });
    }

    /// `joinRoom(code, password)`.
    fn join_room(&mut self, code: &str, password: &str, invite: Option<String>, env: &mut Env) {
        let Some(h) = &self.rooms else { return };
        let events = h.server.subscribe();
        let id = h.server.join(code, password);
        self.ops.push(Op::Enter { id, events, me: who_am_i(env), invite });
    }

    /// `attachRoom`: a CP4 relay room plays the game's own lobby and race protocol inside the relay in CP4's layouts;
    /// an ordinary room the room protocol.
    fn attach_room(&mut self, room: omc_net::room_transport::Room, events: Subscription, me: Me) {
        self.leave_net();
        let Some(h) = &self.rooms else { return };
        let server = h.server.clone();
        if room.relay {
            let relay = RelayTransport::new(server.clone(), events, &room);
            let session = self.classic_session(Box::new(LeavingRelay { relay, server }), &me, Some(mtmnet::packets::Profile::Cp4));
            self.attach(true, NetGame::Classic(Box::new(session)), room.name.clone());
            if let Some(g) = self.game.as_mut() {
                g.cp4 = true;
                g.relay_room = Some(omc_net::game::GameRoom { code: room.code.clone(), name: room.name.clone(), locked: false, classic: false });
            }
            return;
        }
        let lib = Library(self.sums.clone());
        let session = RoomSession::new(server, events, room.clone(), RoomMe { name: me.name, truck: Some(me.truck), skill: Some(me.skill) }, Box::new(lib));
        self.attach(true, NetGame::Rooms(Box::new(session)), room.name);
    }

    fn classic_session(&self, transport: Box<dyn Transport>, me: &Me, profile: Option<mtmnet::packets::Profile>) -> LegacySession {
        let (known, sums) = (self.sums.clone(), self.sums.clone());
        let mut o = LegacyOptions::new(legacy_session::Me { name: me.name.clone(), truck: me.truck.clone(), skill: me.skill.max(0) as u32 });
        o.has_track = Box::new(move |sit| known.has_track(sit));
        o.track_crc = Box::new(move |sit| sums.wait(sit));
        o.profile = profile;
        LegacySession::new(transport, o)
    }

    /// `attach(context, kind, session, transport, me)`.
    fn attach(&mut self, rooms: bool, session: NetGame, name: String) {
        self.game = Some(GameCtx { rooms, session, log: Vec::new(), lines_added: 0, name, last_private: None, cp4: false, relay_room: None, race_news: Vec::new(), penalties: Vec::new(), weekend: Default::default() });
        self.say("", false);
        self.out.push(NetOut::Go(Route::Multiplayer));
    }

    /// `leaveNet`: leave the network game, if any.
    pub fn leave_net(&mut self) {
        if let Some(mut g) = self.game.take() {
            g.session.leave();
        }
        if let Some(c) = &self.classic {
            c.left();
        }
    }

    /// The room server is connected and alive (`context.netRooms?.server.alive`).
    pub fn rooms_alive(&self) -> bool {
        self.rooms.as_ref().is_some_and(|r| r.server.alive())
    }

    // ---- Either kind ----

    /// `applyRaceConfig`: the host's choice on the Races screen (track, laps, weather) as the game's settings, sent to
    /// the others when they changed (0x12 track, 0x16 laps, 0x1b weather; Random is -1).
    fn apply_race_config(&mut self, env: &Env) {
        let (Some(g), Some(config)) = (self.game.as_mut(), env.race_config) else { return };
        if !g.session.is_host() {
            return;
        }
        let st = g.session.state();
        let track = env.catalog.track(&config.track);
        if let Some(t) = track {
            // The others are sent the file and the title: of two tracks of one file, the title says which.
            let now = st.game.track.as_ref().and_then(|(sit, name)| omc_rules::catalog::track_by_title(&env.catalog.tracks, sit, name));
            if now.is_none_or(|n| n.key() != t.key()) {
                let _ = g.session.set_track(&t.file, &t.name);
            }
        }
        let laps = if config.laps >= 1 { config.laps as i32 } else { track.map_or(3, |t| t.default_laps.max(1) as i32) };
        if laps != st.game.laps {
            let _ = g.session.set_laps(laps);
        }
        let weather = config.weather.map_or(-1, |w| w as i32);
        if weather != st.game.weather {
            let _ = g.session.set_weather(weather);
        }
        // An extension mode in an online room (`roomMode`): classic games, classic rooms and CP4 rooms (CP4's own
        // protocol has no mode to send) have none, and race the track.
        if g.rooms && !g.cp4 && !st.room.as_ref().is_some_and(|r| r.classic) {
            let mode = track.and_then(|t| omc_rules::extensions::room_mode(&config.game_mode, t)).unwrap_or("");
            if mode != st.game.mode {
                let _ = g.session.set_mode(mode);
            }
        }
    }

    /// `netLocation`: tell the others where this player is (the Status column), when in a network game.
    pub fn set_location(&mut self, location: i32) {
        if let Some(g) = self.game.as_mut() {
            g.session.set_location(location);
        }
    }

    /// `netGo`: the host's GO starts when every player is ready (Random weather drawn from what the track allows); a
    /// guest's is Ready or Not Ready. Returns an error message, or `None`.
    pub fn net_go(&mut self, env: &mut Env) -> Option<String> {
        let Some(g) = self.game.as_mut() else { return Some((env.t)("Not in a network game.", &[])) };
        let st = g.session.state();
        if !g.session.is_host() {
            let ready = st.players.iter().find(|p| p.local).is_some_and(|p| p.ready);
            g.session.set_ready(!ready);
            return None;
        }
        let catalog = env.catalog;
        if let Some(p) = start_problem(&st, &|f| catalog_has_truck(catalog, f), env.settings.net.allow_missing_trucks, crate::net_weekend::drag_strip(&st, catalog)) {
            return Some(problem_text(env.t, &p));
        }
        if st.weekend.is_some() {
            return crate::net_weekend::begin(g, env).err();
        }
        // Community Patch 4 2.0.52.4's Original Physics (packet 0x2a): the host's "CP4 collisions: Classic boxes".
        g.session.set_original_physics(env.settings.cp4_collision.as_str() == "classic");
        let track = st.game.track.as_ref().and_then(|(sit, name)| omc_rules::catalog::track_by_title(&env.catalog.tracks, sit, name));
        let mask = track.and_then(|t| t.weather_mask);
        let allowed = omc_rules::weather::allowed_weathers(mask);
        let w = allowed[((( env.random)() * allowed.len() as f64).floor() as usize).min(allowed.len() - 1)];
        let rooms = g.rooms;
        let computers = if rooms { pick_computers(env.catalog, env.settings, st.game.computers, env.random) } else { Vec::new() };
        let s = env.settings;
        // The owner's Wheels damage for the whole room; a classic session has no such rule.
        let wheels = rooms.then(|| WheelsRule { on: s.loose_wheels && s.crash_damage, repair_s: Some(f64::from(s.loose_wheels_repair_s)) });
        // The owner's game rules for everyone (game/host-rules.js).
        let classic_room = st.room.as_ref().is_some_and(|r| r.classic);
        let mode = (!st.game.mode.is_empty()).then_some(st.game.mode.as_str());
        let rules = (rooms && !classic_room).then(|| Value::Object(omc_rules::host_rules::host_rules(s, mode, track.map(|t| (t.key(), t.race_type.as_str())))));
        if let Err(e) = g.session.start(|| w, &computers, wheels, rules) {
            return Some(e);
        }
        None
    }

    /// `startNetRace`: the race the host started, as the race screen's params with the network's entrants and seating.
    fn start_net_race(&mut self, e: omc_net::game::GameStart, env: &Env) {
        let Some(g) = self.game.as_mut() else { return };
        let Some(track) = omc_rules::catalog::track_by_title(&env.catalog.tracks, &e.sit, e.track_name.as_deref().unwrap_or("")) else {
            let name = e.track_name.clone().unwrap_or(e.sit.clone());
            self.out.push(NetOut::Alert((env.t)("You do not have this track: <<1>>.", &[name])));
            g.session.race_leave();
            return;
        };
        // A drag weekend's round: this machine's own pass of it, the one it watches, or nothing.
        if let Some(w) = e.weekend.as_ref() {
            let req = crate::net_weekend::race(g, w, e.weather, track, env);
            g.weekend.idle = req.is_none();
            self.out.extend(req.map(|r| NetOut::StartRace(Box::new(r))));
            return;
        }
        let trucks: Vec<&str> = env.catalog.trucks.iter().filter(|t| !t.hidden).map(|t| t.file.as_str()).collect();
        let known = |f: &str| listed_truck(env.catalog.trucks.iter().filter(|t| !t.hidden), f).map(|t| t.file.clone());
        let st = g.session.state();
        let local_truck = st.players.iter().find(|p| p.local).map(|p| p.truck.clone()).unwrap_or_default();
        let mine = known(&local_truck).or(trucks.first().map(|t| t.to_string())).unwrap_or_default();
        let entrants: Vec<NetEntrant> = e
            .entrants
            .iter()
            .map(|x| NetEntrant {
                dpid: x.dpid,
                vehicle: x.vehicle,
                name: x.name.clone(),
                // A truck this install lacks is drawn as the player's own (the game shows its first truck).
                file: known(&x.truck).unwrap_or(mine.clone()),
                local: x.local,
                computer: x.computer,
                owned: x.local || (x.computer && e.host),
            })
            .collect();
        let rooms = g.rooms;
        let cp4 = g.cp4;
        // The owner's game rules; a CP4 host's Original Physics (0x2a) is its "Classic boxes", for this race only.
        let base = if rooms { st.game.rules.clone() } else { None };
        let rules = if st.game.original_physics && !g.session.is_host() {
            let mut m = match base {
                Some(Value::Object(m)) => m,
                _ => serde_json::Map::new(),
            };
            m.insert("cp4Collision".into(), Value::from("classic"));
            Some(Value::Object(m))
        } else {
            base
        };
        let difficulty = rules.as_ref().and_then(|r| r.get("difficulty")).and_then(Value::as_u64).map_or(env.settings.difficulty, |d| d as u32);
        let params = NetRaceParams {
            entrants,
            host: e.host,
            policy: if cp4 { "cp4" } else if rooms { "smooth" } else { "legacy" }.into(),
            // A CP4 room sends a state each physics tick; OpenMTM2's rooms 20 a second; classic 4.
            rate_hz: if cp4 { f64::INFINITY } else if rooms { 20.0 } else { 4.0 },
            wheels: rooms.then_some((st.game.wheels, st.game.wheels_repair_s as f64)),
            rules,
            penalties: g.session.has_penalties(),
            rooms,
            pass: false,
        };
        let req = RaceRequest {
            track: track.key().to_string(),
            mode: track.race_type.clone(),
            laps: e.laps.max(1) as u32,
            difficulty,
            opponents: Vec::new(),
            weather: Some(e.weather.max(0) as u32),
            free_roam: false,
            truck: mine,
            setup: Some(env.driver.garage.clone()),
            demo: false,
            spectator: false,
            tournament: false,
            ai_speed: None,
            drag: None,
            net: Some(params),
            // The room's mode (`roomMode(e.mode)`): rooms only, not in a CP4 room. A mode whose runtime is not ported
            // yet is raced as the track (docs/PARITY.md, Phase 7).
            game_mode: if rooms && !cp4 { omc_rules::extensions::room_mode(&e.mode, track).filter(|m| omc_rules::extensions::is_ported(m)).unwrap_or("").to_string() } else { String::new() },
            ghost: None,
        };
        self.out.push(NetOut::StartRace(Box::new(req)));
    }

    /// A drag weekend's pass is over here (race.js's end, `net.link.passes`): what this machine's trucks made of it, with
    /// the pace truck's time in qualifying. `got` is `None` when it was left without an end.
    pub fn weekend_pass_over(&mut self, params: &NetRaceParams, pass: &omc_rules::drag_weekend::DragPass, got: Option<&[omc_rules::drag_weekend::PassResult]>) {
        let Some(g) = self.game.as_mut() else { return };
        match got {
            Some(got) => g.session.race_passes(&crate::net_weekend::passes(params, pass, got)),
            None => g.session.race_leave(),
        }
        g.session.race_finish();
    }

    // ---- Each frame ----

    /// The requests under way and the session's events (the JavaScript's promises resolving and its listeners).
    pub fn update(&mut self, env: &mut Env) {
        self.poll_ops(env);
        self.poll_rooms(env);
        let now = now_ms();
        let Some(g) = self.game.as_mut() else { return };
        let events = g.session.update(now);
        let muted = chat_settings(&env.settings.net).muted;
        let mut ended = None;
        let mut start = None;
        for ev in events {
            match ev {
                GameEvent::Change => {}
                GameEvent::Chat(c) => {
                    // A muted player's lines are left out, in the lobby and in the race.
                    if !c.own && is_muted(&muted, &c.name) {
                        continue;
                    }
                    if c.private && !c.own {
                        g.last_private = Some((c.from, c.name.clone()));
                    }
                    g.say(ChatLine { from: Some(c.from), name: c.name, text: c.text, private: c.private, priority: c.priority, team: c.team, quick: c.quick, own: c.own, ..Default::default() });
                }
                // `code` and `who` let the race announce a player leaving once.
                GameEvent::Notice { code, text, name } => g.say(ChatLine { text, notice: true, code: Some(code.to_string()), who: name, ..Default::default() }),
                GameEvent::Start(s) => {
                    // What was left of the race before is not this one's.
                    g.race_news.clear();
                    g.weekend.idle = false;
                    start = Some(s);
                }
                GameEvent::RoundOver { id, passes } => g.weekend.over = Some((id, passes)),
                GameEvent::Left { reason } => ended = Some(reason),
                GameEvent::Penalty { truck, total_ms } => g.penalties.push((truck, total_ms)),
                // One who neither races in a drag weekend's round nor watches it has no race to give them to.
                GameEvent::Race(r) => {
                    if !g.weekend.idle {
                        g.race_news.push(r);
                    }
                }
            }
        }
        crate::net_weekend::follow(g, env);
        if let Some(s) = start {
            self.start_net_race(s, env);
        }
        if let Some(reason) = ended {
            let rooms = self.game.take().is_some_and(|g| g.rooms);
            let text = match reason.as_str() {
                "removed" => Some("You have been removed from the game."),
                "closed" => Some("The room was closed."),
                "version" => Some("The host runs a version of the game this one cannot play with."),
                "left" => None,
                _ => Some("The connection to the game was lost."),
            };
            if let Some(t) = text {
                self.out.push(NetOut::Alert((env.t)(t, &[])));
            }
            if reason != "left" {
                self.out.push(NetOut::Go(if rooms && self.rooms_alive() { Route::Rooms { invite: None } } else { Route::NetConnect }));
            }
        }
    }

    fn poll_rooms(&mut self, env: &mut Env) {
        let Some(h) = self.rooms.as_mut() else { return };
        if h.info.is_none() && h.failed.is_none() {
            match h.events.poll_connected() {
                Some(Ok(info)) => h.info = Some(info),
                Some(Err(e)) => h.failed = Some(e.to_string()),
                None => return,
            }
            if let Some(e) = h.failed.clone() {
                let address = h.typed.clone();
                self.view.rooms.connecting = false;
                self.view.rooms.server_line = (env.t)("Not connected to <<1>>.", &[address]);
                self.say((env.t)(&e, &[]), true);
                self.pending_invite = None;
                self.listing_after_connect = false;
                return;
            }
            self.show_server(env);
        }
        // The list's events are not needed: only the replies (kept until polled) and the close matter here.
        if let Some(h) = self.rooms.as_mut() {
            for e in h.events.drain() {
                if let omc_net::room_transport::ServerEvent::Closed { .. } = e {
                    self.view.rooms.connected = false;
                }
                // A reply waited for by an op is on that op's own id; put it back for `poll_reply`.
                if let omc_net::room_transport::ServerEvent::Reply { id, result } = e {
                    if let Some(i) = self.ops.iter().position(|o| matches!(o, Op::List { id: x, .. } if *x == id)) {
                        let quick = match self.ops.remove(i) {
                            Op::List { quick, .. } => quick,
                            _ => None,
                        };
                        self.listed(result, quick, env);
                    }
                }
            }
        }
        if self.view.rooms.connected && self.listing_after_connect {
            self.listing_after_connect = false;
            match self.pending_invite.take() {
                Some(code) => {
                    self.say((env.t)("Joining <<1>>…", std::slice::from_ref(&code)), false);
                    self.join_room(&code, "", Some(code.clone()), env);
                }
                None => self.list_rooms(None),
            }
        }
        self.busy();
    }

    /// A list came: shown, or for Quick Join the fullest open room joined, or a new one made.
    fn listed(&mut self, result: Result<Value, RoomError>, quick: Option<(String, u32)>, env: &mut Env) {
        match result {
            Ok(v) => {
                let rooms = parse_rooms(&v);
                self.view.rooms.list = rooms
                    .iter()
                    .map(|r| RoomRow { code: r.code.clone(), name: r.name.clone(), owner: r.owner.clone(), players: r.players, max_players: r.max_players, track: r.track.as_ref().map(|t| t.name.clone()), state: r.state.clone(), locked: r.locked, classic: r.classic, relay: r.relay })
                    .collect();
                if let Some((name, max)) = quick {
                    let mut open: Vec<&RoomRow> = self.view.rooms.list.iter().filter(|r| r.state == "lobby" && !r.locked && r.players < r.max_players).collect();
                    open.sort_by_key(|a| std::cmp::Reverse(a.players));
                    match open.first().map(|r| r.code.clone()) {
                        Some(code) => {
                            self.say((env.t)("Joining <<1>>…", std::slice::from_ref(&code)), false);
                            self.join_room(&code, "", None, env);
                        }
                        None => {
                            self.say((env.t)("No open room; making one…", &[]), false);
                            let mut c = CreateRoom::new(name);
                            c.max_players = max;
                            self.create_room(c, false, env);
                        }
                    }
                }
            }
            Err(e) => self.say((env.t)(&e.to_string(), &[]), true),
        }
    }

    fn poll_ops(&mut self, env: &mut Env) {
        // Each op moved out and put back while it waits (a Pending gives its answer once).
        let ops = std::mem::take(&mut self.ops);
        for op in ops {
            match op {
                Op::Classic { mut pending, me } => match pending.poll() {
                    None => self.ops.push(Op::Classic { pending, me }),
                    Some(Ok(t)) => {
                        let name = t.name().to_string();
                        let session = self.classic_session(Box::new(t), &me, None);
                        self.leave_net();
                        self.attach(false, NetGame::Classic(Box::new(session)), name);
                    }
                    Some(Err(e)) => self.say((env.t)(&e, &[]), true),
                },
                Op::Enumerate { mut pending, auto } => match pending.poll() {
                    None => self.ops.push(Op::Enumerate { pending, auto }),
                    Some(Ok(found)) => {
                        self.view.found = found.iter().map(|s| FoundGame { instance: s.instance.clone(), name: s.name.clone(), current_players: s.current_players, max_players: s.max_players }).collect();
                        if found.is_empty() {
                            self.say((env.t)("No game answered. Check the address, and that the host's ports are open.", &[]), true);
                        } else {
                            self.say("", false);
                            if auto {
                                let instance = found[0].instance.clone();
                                self.join_found(&instance, env);
                            }
                        }
                    }
                    Some(Err(e)) => self.say((env.t)(&e, &[]), true),
                },
                Op::List { id, quick } => self.ops.push(Op::List { id, quick }),
                Op::Enter { id, mut events, me, invite } => match events.poll_reply(id) {
                    None => self.ops.push(Op::Enter { id, events, me, invite }),
                    Some(Ok(v)) => match parse_room(&v) {
                        Some(room) => self.attach_room(room, events, me),
                        None => self.say((env.t)("The server's answer has no room.", &[]), true),
                    },
                    Some(Err(e)) => {
                        let text = e.to_string();
                        match invite {
                            Some(code) => {
                                // An invite to a room with a password: the screen asks for it.
                                if e.kind() == Some(mtmnet::room::ErrorCode::Password) {
                                    self.view.rooms.ask_password = Some(code);
                                } else {
                                    self.say((env.t)("Room <<1>>: <<2>>", &[code, (env.t)(&text, &[])]), true);
                                }
                                self.list_rooms(None);
                            }
                            None => self.say((env.t)(&text, &[]), true),
                        }
                    }
                },
            }
        }
        self.busy();
    }

    // ---- What the screens show ----

    /// The view the screens read this frame, filled from the session.
    pub fn fill_view(&mut self, env: &Env) {
        self.view.servers = room_server_list(&env.settings.net);
        self.view.game = self.game.as_ref().map(|g| LobbyView { missing: self.missing.view(env.t), ..lobby_view(g, env) });
    }
}

/// The Multiplayer screen's game (multiplayer.js `showPlayers`, `addLine`).
fn lobby_view(g: &GameCtx, env: &Env) -> LobbyView {
    let st = g.session.state();
    let t = env.t;
    let muted = chat_settings(&env.settings.net).muted;
    let truck_name = |file: &str| env.catalog.truck_name(file);
    let players = st
        .players
        .iter()
        .map(|p| {
            let mut label = p.name.clone();
            if p.is_host {
                label += &format!(" ({})", t(if st.rooms { "Owner" } else { "Host" }, &[]));
            }
            if p.computer {
                label += &format!(" ({})", t("Computer", &[]));
            }
            if p.classic_client {
                label += &format!(" ({})", t("Classic", &[]));
            }
            label += &legacy_session::version_text(p.version);
            let missing = !p.truck.is_empty() && !p.computer && !catalog_has_truck(env.catalog, &p.truck);
            let truck = format!("{}{}", if p.truck.is_empty() { String::new() } else { truck_name(&p.truck) }, if missing { format!(" ({})", t("not installed", &[])) } else { String::new() });
            let latency = if !env.settings.net.latency_display {
                String::new()
            } else {
                let word = t(legacy_session::latency_text(p.local, p.latency), &[]);
                match legacy_session::latency_ms(p.local, p.latency) {
                    None => word,
                    Some(ms) => format!("{word} ({ms} ms)"),
                }
            };
            let mut status = t(legacy_session::status_text(p.ready, p.location.max(0) as u32), &[]);
            if p.missing_track {
                status += &format!(" ({})", t("no track", &[]));
            } else if p.other_version {
                status += &format!(" ({})", t("other version", &[]));
            }
            PlayerRow {
                dpid: p.dpid,
                name: p.name.clone(),
                label,
                level: t(legacy_session::skill_text(p.skill.max(0) as u32), &[]),
                truck,
                latency,
                status,
                local: p.local,
                computer: p.computer,
                classic_client: p.classic_client,
                muted: is_muted(&muted, &p.name),
            }
        })
        .collect();
    let catalog = env.catalog;
    let go_problem = if st.is_host { start_problem(&st, &|f| catalog_has_truck(catalog, f), env.settings.net.allow_missing_trucks, crate::net_weekend::drag_strip(&st, catalog)).map(|p| problem_text(t, &p)) } else { None };
    let mode = if st.game.mode.is_empty() { String::new() } else { omc_rules::extension_settings::extension_by_id(&st.game.mode).map_or(st.game.mode.clone(), |e| e.name.to_string()) };
    LobbyView {
        rooms: st.rooms,
        name: g.name.clone(),
        is_host: st.is_host,
        players,
        track: st.game.track.as_ref().map(|(_, n)| n.clone()),
        // multiplayer.js: a mode's length label ("Length" for one without), else Laps.
        length_label: t(if st.game.mode.is_empty() { "Laps" } else { omc_rules::extensions::extension_by_id(&st.game.mode).and_then(|e| e.length).map_or("Length", |l| l.label) }, &[]),
        cp4: g.cp4,
        laps: st.game.laps,
        weather: st.game.weather,
        mode,
        computers: st.game.computers,
        // In a room of any kind, CP4 relay rooms included (multiplayer.js `netRoom`).
        room: g.net_room().map(|r| RoomInfo { code: r.code, locked: r.locked, classic: r.classic }),
        log: g.log.clone(),
        go_problem,
        ready: st.players.iter().find(|p| p.local).is_some_and(|p| p.ready),
        missing: Vec::new(),
        can_weekend: st.can_weekend,
        drag_strip: crate::net_weekend::drag_strip(&st, catalog),
        weekend: crate::net_weekend::view(g, &st),
    }
}

/// The classic game's Status locations by the screen shown (frame.js `NET_LOCATIONS` by backdrop; the race's own is
/// set by the session).
pub fn location_of(route: &Route) -> Option<i32> {
    Some(match route {
        Route::Start => 1,
        Route::Drivers => 2,
        Route::Races | Route::Tournament | Route::DragEvent => 3,
        Route::Garage => 4,
        Route::NetConnect | Route::Rooms { .. } | Route::Multiplayer | Route::NetWeekend => 5,
        Route::Hall { .. } => 6,
        Route::Results => 7,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_net::game::{GamePlayer, GameSettings};

    fn t(tag: &str, args: &[String]) -> String {
        let mut s = tag.to_string();
        for (i, a) in args.iter().enumerate() {
            s = s.replace(&format!("<<{}>>", i + 1), a);
        }
        s
    }

    // tests/room-servers.test.mjs
    #[test]
    fn the_list_starts_with_the_defaults_then_the_servers_used_each_once() {
        assert_eq!(DEFAULT_ROOM_SERVERS, ["multiplayer.openmtm2.workers.dev", "localhost"]);
        assert_eq!(room_server_list(&NetSettings::default()), vec!["multiplayer.openmtm2.workers.dev", "localhost"]);
        let net: NetSettings = serde_json::from_value(serde_json::json!({ "recentServers": ["rooms.example.org", "LOCALHOST", " rooms.example.org ", 7] })).unwrap();
        assert_eq!(room_server_list(&net), vec!["multiplayer.openmtm2.workers.dev", "localhost", "rooms.example.org"]);
    }

    #[test]
    fn a_server_used_goes_first_without_repeats_or_defaults_up_to_the_limit() {
        let mut recent = Vec::new();
        recent = remember_server(&recent, "a.example");
        recent = remember_server(&recent, "b.example");
        recent = remember_server(&recent, "A.example");
        assert_eq!(recent, vec!["A.example", "b.example"]);
        assert_eq!(remember_server(&recent, "multiplayer.openmtm2.workers.dev"), recent, "a default server is already listed");
        assert_eq!(remember_server(&recent, "  "), recent);
        for i in 0..20 {
            recent = remember_server(&recent, &format!("s{i}.example"));
        }
        assert_eq!(recent.len(), RECENT_ROOM_SERVERS);
        assert_eq!(recent[0], "s19.example");
    }

    fn player(name: &str) -> GamePlayer {
        GamePlayer { name: name.into(), ..Default::default() }
    }

    // tests/net-console.test.mjs: the host's start rules
    #[test]
    fn the_host_cannot_start_while_a_player_lacks_the_track_or_a_truck_unless_allowed() {
        let players = vec![
            GamePlayer { local: true, truck: "BIGFOOT.TRK".into(), ..player("Ann") },
            GamePlayer { truck: "CUSTOM.TRK".into(), ready: true, ..player("Ben") },
            GamePlayer { computer: true, truck: "ODD.TRK".into(), ..player("Bot") },
        ];
        let st = |players: Vec<GamePlayer>, track: bool, can_start: bool| GameState {
            game: GameSettings { track: track.then(|| ("TPARK.SIT".into(), "Farm".into())), ..Default::default() },
            players,
            can_start,
            ..Default::default()
        };
        let has = |f: &str| f != "CUSTOM.TRK";
        assert_eq!(start_problem(&st(players.clone(), false, true), &has, false, true).unwrap().text, "Choose a track on the Races screen first.");
        let mut lacking = players.clone();
        lacking[1].missing_track = true;
        let p = start_problem(&st(vec![players[0].clone(), lacking[1].clone()], true, true), &has, false, true).unwrap();
        assert_eq!(p.args, vec![Arg::Text("Ben".into())]);
        assert!(p.text.starts_with("Without the track"));
        let p = start_problem(&st(players.clone(), true, true), &has, false, true).unwrap();
        assert_eq!(p.args, vec![Arg::Text("Ben (CUSTOM.TRK)".into())]);
        assert_eq!(start_problem(&st(players.clone(), true, true), &has, true, true), None);
        assert_eq!(start_problem(&st(players, true, false), &has, true, true).unwrap().text, "Every player must be Ready.");
    }

    #[test]
    fn a_room_s_mode_that_needs_two_trucks_waits_for_a_player_or_a_computer_truck() {
        let me = GamePlayer { local: true, truck: "BIGFOOT.TRK".into(), ..player("Ann") };
        let st = |mode: &str, computers: i32, players: Vec<GamePlayer>| GameState {
            game: GameSettings { track: Some(("TPARK.SIT".into(), "Farm".into())), mode: mode.into(), computers, ..Default::default() },
            players,
            can_start: true,
            ..Default::default()
        };
        let any = |_: &str| true;
        let alone = start_problem(&st("tag", 0, vec![me.clone()]), &any, false, true).unwrap();
        assert!(alone.text.contains("needs <<2>> trucks at least"));
        let tr = |tag: &str, a: &[String]| if tag == "Tag" { "Etiqueta".to_string() } else { t(tag, a) };
        assert_eq!(problem_text(&tr, &alone), "Etiqueta needs 2 trucks at least: wait for players or add computer trucks.");
        assert_eq!(start_problem(&st("tag", 1, vec![me.clone()]), &any, false, true), None, "a computer truck makes two");
        assert_eq!(start_problem(&st("tag", 0, vec![me.clone(), GamePlayer { ready: true, ..player("Ben") }]), &any, false, true), None);
        assert_eq!(start_problem(&st("", 0, vec![me]), &any, false, true), None, "a race needs no second truck");
    }

    // tests/net-weekend.test.mjs "why a weekend cannot begin"
    #[test]
    fn why_a_drag_weekend_cannot_begin() {
        let st = |fill: u32| GameState {
            game: GameSettings { track: Some(("DRAG.SIT".into(), "The Strip".into())), ..Default::default() },
            players: vec![GamePlayer { local: true, ..player("Ann") }],
            weekend: Some(serde_json::json!({ "fill": fill })),
            can_start: true,
            ..Default::default()
        };
        let any = |_: &str| true;
        assert_eq!(start_problem(&st(0), &any, false, false).unwrap().text, "A drag weekend needs a drag strip.");
        assert!(start_problem(&st(0), &any, false, true).unwrap().text.contains("two trucks"));
        assert_eq!(start_problem(&st(8), &any, false, true), None);
    }

    #[test]
    fn names_links_and_computers() {
        assert_eq!(session_name("Ann"), "Ann's Truckin' Game");
        assert_eq!(invite_link("ABC123", Some("rooms.example.org")), "https://juanputrerasm.github.io/OpenMTM2/?room=ABC123&server=rooms.example.org");
        assert_eq!(invite_link("ABC123", None), "https://juanputrerasm.github.io/OpenMTM2/?room=ABC123");
        let mut catalog = Catalog::default();
        assert!(pick_computers(&catalog, &Settings::default(), 3, &mut || 0.5).is_empty(), "no trucks, no computers");
        catalog.trucks.push(omc_rules::catalog::CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() });
        let c = pick_computers(&catalog, &Settings::default(), 2, &mut || 0.5);
        assert_eq!(c.len(), 2);
        assert!(c.iter().all(|c| c.truck == "BIGFOOT.TRK"));
        assert_ne!(c[0].name, c[1].name);
        assert!(catalog_has_truck(&catalog, "bigfoot.trk"));
        assert_eq!(location_of(&Route::Multiplayer), Some(5));
    }
}
