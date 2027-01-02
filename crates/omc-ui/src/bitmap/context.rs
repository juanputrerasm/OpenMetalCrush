//! What the menu screens read and change: the install's art and catalogue, the player's settings, profiles, Hall of
//! Fame and tournaments, the race being chosen. It stands for OpenMTM2's `context` (`src/app/main.js`): the asset
//! worker's calls (`uiImage`, `trackPicture`, `uiText`, `catalog`) become `Art` and `Catalog`, the profile store
//! (`src/app/profile-store.js`) and the tournament host's storage (`src/app/tournament.js`) the `GameData` the app
//! loads and saves.

use super::draw::Image;
use omc_rules::catalog::Catalog;
use omc_rules::hall_of_fame::Hall;
use omc_rules::profile::{Garage, Profiles};
use omc_rules::settings::Settings;
use omc_rules::strings::Strings;
use omc_rules::drag_weekend::{DragPass, DragWeekend};
use omc_rules::tournament::{Run, Tournament};
use omc_rules::winners::ResultRow;
use omc_rules::race_conditions::RaceConditions;
use omc_rules::settings::Physics;
use serde_json::Value;
use std::collections::BTreeMap;

/// The install's menu art, read through the mounted archives (cached by the app).
pub trait Art {
    /// `UI\<name>.BMP`.
    fn ui_image(&mut self, name: &str) -> Option<Image>;
    /// A track's picture by its SIT's stem (`worker/track-picture.js`).
    fn track_picture(&mut self, stem: &str) -> Option<Image>;
    /// A 4x4 Evolution track's picture, `ART\<stem>.TIF` among its game's archives (OMC only, user 2026-12-14).
    fn evo_track_picture(&mut self, _game: &str, _stem: &str) -> Option<Image> {
        None
    }
    /// `UI\<name>.TXT`.
    fn ui_text(&mut self, name: &str) -> Option<String>;
    /// Any text file in the archives (a track's description).
    fn text_file(&mut self, path: &str) -> Option<String>;
}

/// The player's data the app keeps in its config folder; `dirty` says what to write back.
#[derive(Debug, Clone)]
pub struct GameData {
    pub settings: Settings,
    pub profiles: Profiles,
    pub hall: Hall,
    /// The Hall of Fame replay files present in the player's data (`userdata/hall-replays`), with the main race
    /// settings read from each file's header and conditions block. Entries without their file here cannot be watched
    /// or raced against.
    pub hall_replays: BTreeMap<String, HallReplayInfo>,
    /// The player's own tournaments (`tournaments`), as their `.TRN` plus a description.
    pub own_tournaments: Vec<Tournament>,
    /// The stock ones, the mounted `TOURNEY\*.TRN`.
    pub stock_tournaments: Vec<Tournament>,
    /// The tournament under way (`tournamentRun`), with its difficulty, weather and AI speed.
    pub tournament: Option<TournamentRun>,
    /// The drag weekend under way (`context.dragWeekend`): kept for the session only, as OpenMTM2 keeps it.
    pub drag_weekend: Option<DragWeekend>,
    pub dirty: Dirty,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dirty {
    pub settings: bool,
    pub profiles: bool,
    pub hall: bool,
    pub tournaments: bool,
    pub run: bool,
}

/// `context.tournament` without its catalogue lists (the app's catalogue is at hand).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentRun {
    pub run: Run,
    pub difficulty: u32,
    pub weather: Value,
    pub ai_speed: Option<f64>,
    #[serde(default)]
    pub description: String,
}

impl GameData {
    /// A setting OpenMetalCrush's `Settings` keeps among the unported keys (`extra`): `lastTrack`, `spectator`.
    pub fn extra_str(&self, key: &str) -> Option<String> {
        self.settings.extra.get(key).and_then(Value::as_str).map(String::from)
    }

    pub fn set_extra(&mut self, key: &str, v: Value) {
        if self.settings.extra.get(key) != Some(&v) {
            self.settings.extra.insert(key.into(), v);
            self.dirty.settings = true;
        }
    }

    pub fn extra_bool(&self, key: &str) -> bool {
        self.settings.extra.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Whether a Hall of Fame entry's saved replay file is present.
    pub fn has_hall_replay(&self, id: &str) -> bool {
        self.hall_replays.contains_key(id)
    }

    /// The main race settings read from a saved Hall of Fame replay file.
    pub fn hall_replay_info(&self, id: &str) -> Option<&HallReplayInfo> {
        self.hall_replays.get(id)
    }

    /// Whether any saved Hall of Fame entry on this track has its replay file present, so it can be raced against
    /// as a ghost.
    pub fn track_has_hall_replay(&self, track: &str) -> bool {
        self.hall.entries.iter().any(|e| e.track.eq_ignore_ascii_case(track) && e.replay.as_deref().is_some_and(|id| self.hall_replays.contains_key(id)))
    }
}

/// The main race settings from a saved Hall of Fame replay file, shown on the Hall of Fame page before a ghost race.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HallReplayInfo {
    /// The weather in the replay header (index into `WEATHER_NAMES`).
    pub weather: u32,
    /// The resolved physics model in the trailing conditions block, when the file has one.
    pub physics: Option<Physics>,
    /// The recorded race difficulty in the conditions block, when present.
    pub difficulty: Option<u32>,
}

/// Another recorded run raced against live as a see-through ghost.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostRaceRun {
    /// The recorded truck's file (built with the race so the ghost has a model).
    pub truck: String,
    /// The replay's text.
    pub replay_text: String,
}

/// A saved Hall of Fame recording (or another recorded run) to race against as a see-through ghost: its replay key,
/// the recorded truck's file (built with the race so the ghost has a model), and the race conditions it carries.
#[derive(Debug, Clone, PartialEq)]
pub struct GhostRaceParams {
    pub replay_id: String,
    pub truck: String,
    pub conditions: Option<RaceConditions>,
    /// The replay's text when it does not live in the player's Hall of Fame files.
    pub replay_text: Option<String>,
    /// More ghosts raced alongside the first.
    pub extra: Vec<GhostRaceRun>,
}

/// What the Races screen chose (`setRaceConfig`): the bar's GO starts it from any screen.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceConfig {
    pub mode: String,
    pub track: String,
    pub laps: u32,
    pub difficulty: u32,
    pub game_mode: String,
    pub opponents: Vec<String>,
    /// A weather number, or `None` for Random.
    pub weather: Option<u32>,
    pub free_roam: bool,
    pub spectator: bool,
    pub playable: bool,
}

/// A race to start (the race screen's params, `goRace` / `goDemo` / `runEvent`).
#[derive(Debug, Clone, PartialEq)]
pub struct RaceRequest {
    /// The track's file in the catalogue (`TPARK.SIT`).
    pub track: String,
    /// The race type it is run as.
    pub mode: String,
    pub laps: u32,
    pub difficulty: u32,
    pub opponents: Vec<String>,
    /// `None`: Random, drawn from what the track allows.
    pub weather: Option<u32>,
    pub free_roam: bool,
    /// The player's truck (spectator mode: the first of the watched ones).
    pub truck: String,
    pub setup: Option<Garage>,
    pub demo: bool,
    pub spectator: bool,
    pub tournament: bool,
    pub ai_speed: Option<f64>,
    /// A drag weekend's pass (`params.drag`): who is in which lane; its results go back to the weekend.
    pub drag: Option<DragPass>,
    /// A network race (`params.net`, app/net.js `startNetRace`): who drives which vehicle and how the trucks go.
    pub net: Option<NetRaceParams>,
    /// The extension mode it plays (`params.gameMode`, game/extensions), empty for the track's own race.
    pub game_mode: String,
    /// A Hall of Fame recording to race against as a ghost.
    pub ghost: Option<GhostRaceParams>,
}

/// A network race's part of the race's params (`params.net`): the session's entrants and seating, the host, how remote
/// trucks follow their updates and how often ours go, and the owner's rules. The session itself stays with the app's
/// network game (`net.session.raceLink()`).
#[derive(Debug, Clone, PartialEq)]
pub struct NetRaceParams {
    /// Every truck of the race, each with the network's vehicle number (its grid slot is `vehicle - 1`).
    pub entrants: Vec<NetEntrant>,
    /// This machine hosts (the room's owner): it sends the start positions and drives the computer trucks.
    pub host: bool,
    /// "legacy" (a classic game), "smooth" (a room) or "cp4" (a CP4 relay room).
    pub policy: String,
    /// How often this machine's trucks go: 4 a second classic, 20 in a room, every physics tick in a CP4 room
    /// (infinite).
    pub rate_hz: f64,
    /// The room's Wheels damage (on, back on after s); rooms only.
    pub wheels: Option<(bool, f64)>,
    /// The owner's game rules (game/host-rules.js), applied over this player's settings for the race.
    pub rules: Option<Value>,
    /// The session carries a Parallel race's penalties (packet 0x2b).
    pub penalties: bool,
    /// An online room (the chat's longer lines; rooms' team lines).
    pub rooms: bool,
    /// A drag weekend's pass (`net.pass`): each machine has its own tree and judges its own trucks, nobody hosts it. The
    /// entrants are then in the order of the request's `drag`; vehicle 0 is the pace truck, this machine's alone.
    pub pass: bool,
}

/// One truck of a network race (`startNetRace`'s `entrants`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetEntrant {
    /// The member id or DPID of who drives it; a computer truck's own id.
    pub dpid: u32,
    pub vehicle: u32,
    pub name: String,
    /// The truck as this install draws it (the player's own where this install lacks it).
    pub file: String,
    pub local: bool,
    pub computer: bool,
    /// Simulated here and sent: the player's, and the computer trucks' on the host.
    pub owned: bool,
}

/// Where a race entered the Hall of Fame: its board's track and row (0 is best), for the Hall opened from the Winner's
/// Circle (`context.lastResults.hall` in OpenMTM2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HallFocus {
    pub track: String,
    pub selected: usize,
}

/// The race that was run, as the results screen takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceResults {
    pub request: RaceRequest,
    /// In the race's order; `player` marks the player's row.
    pub rows: Vec<ResultRow>,
    /// An instant replay of it is kept.
    pub replay: bool,
    /// The Hall of Fame place it took, and the like (`take_results`).
    pub note: Option<String>,
    /// The Hall of Fame board and row it took, when it took one (`take_results`).
    pub hall: Option<HallFocus>,
    /// The imported mutators it was driven with, by name: no Hall of Fame place then.
    pub mutators: Vec<String>,
}

/// What a screen asks the app to do.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)] // a few a frame at most
pub enum MenuAction {
    StartRace(RaceRequest),
    /// The Options dialog (egui).
    OpenOptions,
    /// The window button between Options and the X (OMC only, user 2026-12-14): full screen or windowed.
    ToggleFullscreen,
    Minimize,
    /// The POD Manager button where Options was (OMC only, user 2026-12-14).
    OpenPodManager,
    /// The Options dialog on one extension's settings (the Races screen's Settings beside Mode).
    OpenExtensionOptions(String),
    /// The Web Page button: mtm2.com in the system's browser.
    OpenUrl(String),
    /// The results' Instant Replay.
    InstantReplay,
    /// The Hall of Fame's saved replay of an entry's human-driven truck, by its replay key (`omc_rules::hall_of_fame::replay_id`).
    HallReplay(String),
    /// Race against a saved Hall of Fame recording as a ghost, by its replay key.
    HallRace(String),
    /// Fly-by on a track, in a weather (`None`: Random).
    FlyBy { track: String, weather: Option<u32> },
    /// A message for the player (`showAlert`).
    Alert(String),
    /// A file to open (the page's file picker): the app asks for one and hands its bytes back in `MenuContext::file`
    /// with this `purpose`.
    OpenFile { purpose: &'static str, title: &'static str, extensions: &'static [&'static str] },
    /// A file to save (the page's download): the app asks where and writes `bytes` there.
    SaveFile { title: &'static str, name: String, bytes: Vec<u8>, extensions: &'static [&'static str] },
    /// Something of the network game (`app/net.js`; `bitmap::net`).
    Net(super::net::NetRequest),
    /// Enter or leave headset mode (`app/xr.js`).
    ToggleVr,
    Quit,
}

/// A truck turning in a menu (`render/truck-preview.js`): the screen's rectangle on the stage and the truck's file.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewRequest {
    pub truck: String,
    pub rect: [f32; 4],
    /// "turn" (Driver Check-in), "crown" (the winner) or "still".
    pub mode: &'static str,
    /// The player's hand on a "turn" preview's camera this frame (OMC only).
    pub control: PreviewControl,
}

/// The player's hand on the Driver Check-in preview's camera (OMC only, user 2026-12-03): a drag across it turns the
/// camera round the truck, the wheel over it zooms.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PreviewControl {
    /// The pointer's drag across the preview this frame, stage pixels, right positive.
    pub drag: f32,
    /// The press is held on the preview (a drag, moving or not).
    pub held: bool,
    /// Wheel lines over the preview, down (zoom out) positive.
    pub zoom: f32,
}

/// A file the player picked after `MenuAction::OpenFile`.
#[derive(Debug, Clone, PartialEq)]
pub struct PickedFile {
    pub purpose: &'static str,
    /// Its name, without the folder.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Everything a screen gets for one frame.
pub struct MenuContext<'a> {
    pub art: &'a mut dyn Art,
    pub catalog: &'a Catalog,
    pub data: &'a mut GameData,
    pub race_config: &'a mut Option<RaceConfig>,
    pub results: Option<&'a RaceResults>,
    /// The name and version the About screen and the start show (`product.rs`).
    pub product: (&'a str, &'a str),
    /// The build of this version (`product::BUILD`, from the `v<version>_b<n>` tags), shown on About.
    pub build: &'a str,
    /// The window fills the screen (the window button shows "restore").
    pub fullscreen: bool,
    /// What the mounted archives let the game offer.
    pub features: omc_rules::mounts::GameFeatures,
    /// The most trucks a race may have, by the settings, the player's truck and the track (none: any run from a grid):
    /// eight, or more with an imported mutator that makes room (app/extensions.js `fieldSize`).
    pub field_size: &'a dyn Fn(&omc_rules::settings::Settings, Option<&str>, Option<&omc_rules::catalog::CatalogTrack>) -> usize,
    /// The truck preview a screen wants drawn this frame.
    pub preview: Option<PreviewRequest>,
    /// A second one beside it (the Winner's Circle's second place, a "still").
    pub preview_second: Option<PreviewRequest>,
    pub actions: Vec<MenuAction>,
    /// The menu sounds to play (`audio/menu-sounds.js`: `STARTOFF`, `GOOFF`, `SLIDERUP`, `SLIDERDN`, `TRACK`), with
    /// their gain.
    pub sounds: Vec<(&'static str, f32)>,
    /// A sound looped while the screen shows it (the Winner's Circle's crowd, CROWD on its KLP): named each frame, it
    /// stops when a frame no longer names it.
    pub looped: Option<&'static str>,
    /// The file the player picked for the screen that asked (`OpenFile`); the screen takes it.
    pub file: Option<PickedFile>,
    pub now_ms: f64,
    /// The day, `YYYY-MM-DD`, for a Hall of Fame entry.
    pub today: String,
    /// A random number in [0, 1), for the draws the screens make.
    pub random: &'a mut dyn FnMut() -> f64,
    /// The network game and the multiplayer screens' state (`context.net`; `bitmap::net`).
    pub net: &'a super::net::NetView,
    /// The message table in force (`context.t`): the language's, the install's `.LOC` first. Every player-visible text
    /// of the screens goes through it by its English tag, as OpenMTM2's screens call `t(...)`.
    pub strings: &'a Strings,
    /// Whether an OpenXR runtime or mock VR headset is available to enter.
    pub vr_available: bool,
    /// Whether the app is currently presenting in VR.
    pub vr_active: bool,
}

impl MenuContext<'_> {
    /// `t(tag, ...args)`: the tag's text in the table in force, `<<n>>` filled.
    pub fn t(&self, tag: &str, args: &[&str]) -> String {
        self.strings.t(tag, args)
    }

    /// `t(tag)`.
    pub fn tr(&self, tag: &str) -> String {
        self.strings.tr(tag)
    }

    /// The picked file for `purpose`, taken.
    pub fn take_file(&mut self, purpose: &str) -> Option<PickedFile> {
        if self.file.as_ref().is_some_and(|f| f.purpose == purpose) {
            self.file.take()
        } else {
            None
        }
    }

    pub fn trucks_shown(&self) -> Vec<&omc_rules::catalog::CatalogTruck> {
        self.catalog.trucks.iter().filter(|t| !t.hidden).collect()
    }

    pub fn tracks_shown(&self) -> Vec<&omc_rules::catalog::CatalogTrack> {
        let hidden = self.data.settings.show_hidden_tracks;
        self.catalog.tracks.iter().filter(|t| hidden || !t.hidden).collect()
    }

    /// The current driver's truck, or the first one shown.
    pub fn player_truck(&self) -> Option<String> {
        let shown = self.trucks_shown();
        let last = self.data.profiles.current_driver().last_truck.as_deref().and_then(|f| self.catalog.truck(f)).map(|t| t.file.as_str());
        shown.iter().find(|t| Some(t.file.as_str()) == last).or(shown.first()).map(|t| t.file.clone())
    }
}
