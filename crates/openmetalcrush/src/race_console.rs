//! The race's console commands, ported from OpenMTM2 `src/ui/screens/race.js` (the `commands` it hands
//! `createConsole`, near its end): `info`, `bots`, `physics`, `backdrop`, `overlap`, `addbot`, `kickbot`, `laps`,
//! `finish`, `map`, `weather`, `skill`, `truck`, `freeroam`, `exit`, `restart`, `quit` and `tourney`, with `fly` and
//! `watch` in a watched race. `fps`, `sound`, `music` and `distance` are the console's own (omc-ui
//! `register_settings_commands`). A network race's commands (`ui/net-console.js`) come with multiplayer (Phase 6):
//! OpenMTM2 registers them only in a network race, so an offline race has none.
//!
//! The commands run inside the console's egui pass; what they cannot do there (start the race again, change the
//! weather, end the race) they leave on the desk (`Desk::requests`) for the race to act on after the frame. Where
//! race.js restarts the race with changed params (`router.go("race", { ...params, ...changes })`), a command leaves
//! the changed request.

use crate::panels::ConsoleCx;
use omc_rules::catalog::Catalog;
use omc_rules::settings::{physics_model, PHYSICS_MODELS};
use omc_rules::tournament::Run;
use omc_rules::weather::WEATHER_NAMES;
use omc_ui::bitmap::context::RaceRequest;
use omc_ui::panels::console::{Command, Console};
use std::cell::RefCell;
use std::rc::Rc;

/// The commands this module registers (to take them off again when the race ends).
pub const RACE_COMMANDS: [&str; 22] = [
    "info", "bots", "fly", "watch", "physics", "backdrop", "overlap", "addbot", "kickbot", "laps", "finish", "map", "weather", "skill", "truck", "freeroam",
    "exit", "restart", "quit", "tourney", "camera", "helipath",
];

/// The opponents' difficulties as the console names them (`SKILLS`).
pub const SKILLS: [&str; 4] = ["rookie", "intermediate", "professional", "sonic"];

/// What a command asks of the race.
#[derive(Debug, Clone, PartialEq)]
pub enum DeskRequest {
    /// Start again with this request (and the ground tiles' overlap, when the command set it).
    Restart(Box<RaceRequest>, Option<bool>),
    Weather(i32),
    Finish,
    Quit,
    CloseConsole,
    /// The free camera on or off (spectator mode).
    Fly(bool),
    /// The camera on this truck (spectator mode).
    Watch(usize),
    /// Another tournament event (`moveToEvent`), by index; the events' count means the end.
    Tourney(usize),
    /// A fly-by's `follow` and `flycontrols` (`fly_by`).
    Follow(bool),
    Scheme(omc_rules::settings::FlyControls),
    /// A fly-by again on a track (by file), in a weather (None: Random), with the tiles' overlap when set.
    FlyBy(String, Option<i32>, Option<bool>),
    /// The `camera` command (OMC only): the race's camera to follow the settings the command changed.
    Camera(CameraRequest),
}

/// What the `camera` command asks of the race's camera (OMC only, user 2026-12-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRequest {
    /// This view now (an id of `cameras::short_view_choices`).
    View(u32),
    /// The camera options changed: the cycle, the free look.
    Options,
    /// The camera options, each view's tilt, zoom and turn and the view back to their defaults.
    Reset,
}

/// A view's name as the `camera` command shows it: another game's view by its own label ("MTM1 Chase Near").
pub fn view_label(m: &omc_rules::cameras::CameraMode) -> &'static str {
    m.choice.unwrap_or(m.name)
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase()
}

/// The view a `camera` word names: its number, or its name (whole, then its start, then any part of it); of views
/// with the same name, the one in `system` (the Camera key's views) first.
pub fn find_view(word: &str, system: &[u32]) -> Option<u32> {
    let all = omc_rules::cameras::short_view_choices();
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()) {
        return word.parse::<u32>().ok().filter(|id| all.iter().any(|m| m.id == *id));
    }
    let w = squeeze(word);
    if w.is_empty() {
        return None;
    }
    let mut ranked: Vec<(u32, bool, u32)> = all
        .iter()
        .filter_map(|m| {
            let (label, name) = (squeeze(view_label(m)), squeeze(m.name));
            let rank = if label == w || name == w {
                0
            } else if label.starts_with(&w) || name.starts_with(&w) {
                1
            } else if label.contains(&w) {
                2
            } else {
                return None;
            };
            Some((rank, !system.contains(&m.id), m.id))
        })
        .collect();
    ranked.sort();
    ranked.first().map(|r| r.2)
}

/// The camera's options and views as the `camera` command reports them.
fn camera_status(s: &omc_rules::settings::Settings) -> String {
    use omc_rules::cameras::{camera_mode, short_view_choices, short_views, system_views};
    let name = |id: u32| camera_mode(id).map(view_label).unwrap_or("?");
    let list = |ids: &[u32]| ids.iter().map(|&id| format!("{id} {}", name(id))).collect::<Vec<_>>().join(", ");
    let system = system_views(&s.camera_system, s.z_mode_cameras);
    let all: Vec<u32> = short_view_choices().iter().map(|m| m.id).collect();
    [
        format!("View: {} {}. Camera system: {}.", s.view, name(s.view), s.camera_system.to_uppercase()),
        format!(
            "Cycle: {}{}.",
            if s.short_view_cycle { "short" } else { "normal" },
            if s.short_view_cycle { format!(" ({})", list(&short_views(Some(&s.short_views)))) } else { format!(" ({})", list(&system)) }
        ),
        format!("Free look: {}, Click to look: {}, Reverse free look: {}.", said(s.free_look), said(s.free_look_drag), said(s.free_look_invert)),
        format!("Views: {}.", list(&all)),
        "Usage: camera <view|cycle normal|cycle short|freelook 0|1|clicklook 0|1|reverse 0|1|reset>".to_string(),
    ]
    .join("\n")
}

/// The race as the commands see it, kept up to date by the race while the console is open.
#[derive(Debug, Clone, Default)]
pub struct Desk {
    pub request: Option<RaceRequest>,
    pub catalog: Option<Rc<Catalog>>,
    pub tournament: Option<Run>,
    /// The truck files and drivers, in grid order, and the player's slot.
    pub entrants: Vec<(String, String)>,
    pub player: usize,
    pub track_name: String,
    pub track_file: String,
    pub game: String,
    pub track_type: String,
    pub look: String,
    pub pos: [f64; 3],
    pub lap: Option<(u32, u32)>,
    pub summit: bool,
    pub weather: i32,
    pub weather_mask: Option<u32>,
    pub backdrops: bool,
    pub tile_overlap: bool,
    pub speed_ft: f64,
    pub gear: i32,
    pub rpm: f64,
    pub heading_deg: f64,
    pub clock: f64,
    pub place: Option<(usize, usize)>,
    pub checkpoint: Option<(usize, usize)>,
    pub objects: usize,
    pub finishing: bool,
    pub free_roam_only: bool,
    pub spectator: bool,
    pub flying: bool,
    /// A fly-by's controls (None in a race), for its banner (`fly_by::banner`).
    pub fly_scheme: Option<omc_rules::settings::FlyControls>,
    pub watched: usize,
    pub physics_setting: String,
    pub physics: String,
    pub grid_slots: usize,
    pub requests: Vec<DeskRequest>,
}

pub type SharedDesk = Rc<RefCell<Desk>>;

/// `onOff`: 1 or on, 0 or off.
pub fn on_off(word: Option<&&str>) -> Option<bool> {
    match word.map(|w| w.to_lowercase()).as_deref() {
        Some("1") | Some("on") => Some(true),
        Some("0") | Some("off") => Some(false),
        _ => None,
    }
}

fn said(on: bool) -> &'static str {
    if on {
        "on"
    } else {
        "off"
    }
}

fn usage(syntax: &str, now: impl std::fmt::Display) -> String {
    format!("Usage: {syntax}. Now {now}.")
}

/// The weather's console names: "clear", "densefog" (`weatherNames`).
pub fn weather_names() -> Vec<String> {
    WEATHER_NAMES.iter().map(|n| n.to_lowercase().replace(' ', "")).collect()
}

/// A weather by its number or the start of its name.
pub fn weather_index(word: &str) -> Option<usize> {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()) {
        return word.parse::<usize>().ok().filter(|&i| i < WEATHER_NAMES.len());
    }
    let w = word.to_lowercase();
    weather_names().iter().position(|n| !w.is_empty() && n.starts_with(&w))
}

/// A difficulty by its number (0 to 3) or the start of its name.
pub fn skill_index(word: &str) -> Option<usize> {
    if word.len() == 1 && ('0'..='3').contains(&word.chars().next().unwrap_or('x')) {
        return word.parse().ok();
    }
    let w = word.to_lowercase();
    SKILLS.iter().position(|n| !w.is_empty() && n.starts_with(&w))
}

fn bare(file: &str) -> String {
    omc_rules::truck_files::truck_stem(&file.trim().to_uppercase()).to_string()
}

fn sit_stem(file: &str) -> String {
    let u = file.to_uppercase();
    for x in [".SIT", ".SI2", ".SI3"] {
        if let Some(s) = u.strip_suffix(x) {
            return s.to_string();
        }
    }
    u
}

/// `findTruck`: by file, by name, then by a part of the name.
pub fn find_truck<'a>(catalog: &'a Catalog, text: &str) -> Option<&'a omc_rules::catalog::CatalogTruck> {
    let w = bare(text);
    let shown: Vec<_> = catalog.trucks.iter().filter(|t| !t.hidden).collect();
    shown.iter().find(|t| bare(&t.file) == w).or_else(|| shown.iter().find(|t| t.name.to_uppercase() == w)).or_else(|| shown.iter().find(|t| t.name.to_uppercase().contains(&w))).copied()
}

/// `loadTrackByName`: by file, stem, title, then a part of the title.
pub fn find_track<'a>(catalog: &'a Catalog, name: &str) -> Option<&'a omc_rules::catalog::CatalogTrack> {
    let n = name.trim().to_uppercase();
    let wanted = sit_stem(&n);
    let t = &catalog.tracks;
    t.iter()
        .find(|x| x.file.to_uppercase() == n)
        .or_else(|| t.iter().find(|x| sit_stem(&x.file) == wanted))
        .or_else(|| t.iter().find(|x| x.name.to_uppercase() == wanted))
        .or_else(|| t.iter().find(|x| x.name.to_uppercase().contains(&wanted)))
}

/// Another track's request with the same trucks and settings (`loadTrackByName`).
pub fn request_for_track(req: &RaceRequest, track: &omc_rules::catalog::CatalogTrack) -> RaceRequest {
    RaceRequest {
        track: track.file.clone(),
        mode: track.race_type.clone(),
        laps: track.default_laps.max(1),
        free_roam: req.free_roam || track.free_roam_only,
        ..req.clone()
    }
}

impl Desk {
    fn truck_name(&self, file: &str) -> String {
        self.catalog.as_ref().map(|c| c.truck_name(file)).unwrap_or_else(|| file.to_string())
    }

    fn bots(&self) -> Vec<(String, String)> {
        self.entrants.iter().enumerate().filter(|(i, _)| *i != self.player).map(|(_, e)| e.clone()).collect()
    }

    fn free_roam(&self) -> bool {
        self.request.as_ref().is_some_and(|r| r.free_roam) || self.lap.is_none() && !self.summit
    }

    fn restart(&mut self, change: impl FnOnce(&mut RaceRequest)) -> Result<(), String> {
        let Some(mut r) = self.request.clone() else { return Err("This race was started from the command line: it cannot be started again from here.".into()) };
        change(&mut r);
        self.requests.push(DeskRequest::Restart(Box::new(r), None));
        Ok(())
    }

    /// The lines the console opens with, and `info`'s first ones (`summary`).
    pub fn summary(&self) -> String {
        let mine = self.entrants.get(self.player).map(|e| e.0.clone()).unwrap_or_default();
        let lap = match (self.free_roam(), self.lap) {
            (true, _) => "free roam".to_string(),
            _ if self.summit => "Rumble".to_string(),
            (false, Some((l, n))) => format!("Lap {l}/{n}"),
            (false, None) => "free roam".to_string(),
        };
        [
            format!("Track: {} ({}), Truck: {} ({mine})", self.track_name, self.track_file, self.truck_name(&mine)),
            format!(
                "Position X:{} Y:{} Z:{}, {lap}, Weather: {}, Backdrop: {}, Bots: {}",
                self.pos[0].round(),
                self.pos[1].round(),
                self.pos[2].round(),
                WEATHER_NAMES.get(self.weather.max(0) as usize).copied().unwrap_or("Clear"),
                said(self.backdrops),
                self.bots().len()
            ),
        ]
        .join("\n")
    }
}

/// The console's banner in a race (`banner`).
pub fn banner(desk: &Desk) -> String {
    format!("{}\n{}\nType help for commands", crate::product::watermark(), desk.summary())
}

/// Take the race's commands off the console (the race is over).
pub fn unregister(console: &mut Console<ConsoleCx>) {
    for n in RACE_COMMANDS {
        console.unregister(n);
    }
}

/// Register the race's commands over `desk`. `spectator` adds `fly` and `watch`.
pub fn register(console: &mut Console<ConsoleCx>, desk: &SharedDesk, spectator: bool, sim: crossbeam_channel::Sender<crate::sim_thread::SimCommand>) {
    let d = desk.clone();
    console.register(
        "info",
        Command::new(None, "the track, the truck and the simulation, as they are now", move |cx: &mut ConsoleCx, _, _| {
            let d = d.borrow();
            let s = &cx.settings;
            let skill = d.request.as_ref().map(|r| r.difficulty as usize).unwrap_or(2).min(2);
            let sonic = if skill == 2 && s.sonic_trucks { " (sonic)" } else { "" };
            let gear = match d.gear {
                2 => "R".to_string(),
                3 => "N".to_string(),
                g if g >= 4 => (g - 3).to_string(),
                _ => "-".to_string(),
            };
            Ok(Some(
                [
                    crate::product::watermark(),
                    d.summary(),
                    format!("Game: {}, Type: {}, Skill: {}{sonic}, Look: {}", d.game, d.track_type, SKILLS[skill], d.look),
                    format!(
                        "Physics: {} ({})",
                        if d.physics_setting == "auto" { format!("auto: {}", d.physics) } else { d.physics.clone() },
                        physics_model(&d.physics).label
                    ),
                    format!("Speed: {} mph, Gear: {gear}, RPM: {}, Heading: {} deg", (d.speed_ft * 0.6818).round(), d.rpm.round(), d.heading_deg.round()),
                    format!(
                        "Clock: {}, Place: {}, Checkpoint: {}",
                        crate::race_hud::format_race_time(d.clock),
                        d.place.map(|(p, n)| format!("{p}/{n}")).unwrap_or("-".into()),
                        d.checkpoint.map(|(c, n)| format!("{c}/{n}")).unwrap_or("-".into())
                    ),
                    format!(
                        "Overlap: {}, Music: {}, Sound: {}, Trucks: {}, Objects: {}",
                        said(d.tile_overlap),
                        said(s.sound.music > 0.0),
                        said(!s.sound.muted),
                        d.entrants.len(),
                        d.objects
                    ),
                ]
                .join("\n"),
            ))
        }),
    );
    let d = desk.clone();
    console.register(
        "bots",
        Command::new(None, "lists the computer opponents: number, driver, truck", move |_, _, _| {
            let d = d.borrow();
            let b = d.bots();
            if b.is_empty() {
                return Ok(Some("There are no computer opponents.".into()));
            }
            Ok(Some(b.iter().enumerate().map(|(i, (file, name))| format!("{}  {name:<10} {} ({file})", i + 1, d.truck_name(file))).collect::<Vec<_>>().join("\n")))
        }),
    );
    if spectator {
        let d = desk.clone();
        console.register(
            "fly",
            Command::new(Some("fly <0|1>"), "the free camera in a watched race (the B key)", move |_, args, _| {
                let mut d = d.borrow_mut();
                let Some(on) = on_off(args.first()) else { return Ok(Some(usage("fly <0|1>", said(d.flying)))) };
                d.requests.push(DeskRequest::Fly(on));
                Ok(Some(format!("Free camera {}.", said(on))))
            }),
        );
        let d = desk.clone();
        console.register(
            "watch",
            Command::new(Some("watch <n>"), "the truck the camera is on, 1 to the number of trucks", move |_, args, _| {
                let mut d = d.borrow_mut();
                let n = args.first().and_then(|w| w.parse::<usize>().ok()).unwrap_or(0);
                let count = d.entrants.len();
                if !(1..=count).contains(&n) {
                    let w = d.watched.min(count.saturating_sub(1));
                    let name = d.entrants.get(w).map(|e| d.truck_name(&e.0)).unwrap_or_default();
                    return Ok(Some(usage(&format!("watch <1-{count}>"), format!("{}, {name}", w + 1))));
                }
                let name = d.truck_name(&d.entrants[n - 1].0);
                d.requests.push(DeskRequest::Watch(n - 1));
                Ok(Some(format!("Watching {name}.")))
            }),
        );
    }
    // OMC's own (user 2026-12-10): the camera from the console, kept for the next races as the Options keep it.
    let d = desk.clone();
    console.register(
        "camera",
        Command::new(
            Some("camera <view|cycle|freelook|clicklook|reverse|reset>"),
            "the camera: a view by number or name, the normal or short cycle, free look, click to look, reverse free look, or reset to the defaults",
            move |cx: &mut ConsoleCx, args, _| {
                let s = &mut cx.settings;
                let word = args.first().map(|w| w.to_lowercase()).unwrap_or_default();
                // An on/off word after the setting's name, or its usage and how it is now.
                let flag = |name: &str, now: bool| on_off(args.get(1)).ok_or_else(|| usage(&format!("camera {name} <0|1>"), said(now)));
                let said_now = match word.as_str() {
                    "" | "status" | "views" => return Ok(Some(camera_status(s))),
                    "cycle" => {
                        let short = match args.get(1).map(|w| w.to_lowercase()).as_deref() {
                            Some("short" | "s" | "1" | "on") => true,
                            Some("normal" | "n" | "0" | "off" | "full") => false,
                            _ => return Ok(Some(usage("camera cycle <normal|short>", if s.short_view_cycle { "short" } else { "normal" }))),
                        };
                        s.short_view_cycle = short;
                        format!("Camera cycle: {}.", if short { "short" } else { "normal" })
                    }
                    "freelook" | "free" | "look" => match flag("freelook", s.free_look) {
                        Ok(on) => {
                            s.free_look = on;
                            format!("Free look {}.", said(on))
                        }
                        Err(u) => return Ok(Some(u)),
                    },
                    "clicklook" | "click" => match flag("clicklook", s.free_look_drag) {
                        Ok(on) => {
                            s.free_look_drag = on;
                            format!("Click to look {}{}.", said(on), if on && !s.free_look { " (free look is off)" } else { "" })
                        }
                        Err(u) => return Ok(Some(u)),
                    },
                    "reverse" | "invert" => match flag("reverse", s.free_look_invert) {
                        Ok(on) => {
                            s.free_look_invert = on;
                            format!("Reverse free look {}.", said(on))
                        }
                        Err(u) => return Ok(Some(u)),
                    },
                    "reset" | "default" | "defaults" => {
                        let d0 = omc_rules::settings::Settings::default();
                        s.camera_system = d0.camera_system;
                        s.short_view_cycle = d0.short_view_cycle;
                        s.short_views = d0.short_views;
                        s.camera_clearance = d0.camera_clearance;
                        s.camera_follow_slope = d0.camera_follow_slope;
                        s.advanced_follow_hill = d0.advanced_follow_hill;
                        s.chase_fov = d0.chase_fov;
                        s.camera_tilt_swap = d0.camera_tilt_swap;
                        s.inertia_lens = d0.inertia_lens;
                        s.free_look = d0.free_look;
                        s.free_look_invert = d0.free_look_invert;
                        s.free_look_hold = d0.free_look_hold;
                        s.free_look_drag = d0.free_look_drag;
                        s.camera_tilt = d0.camera_tilt;
                        s.camera_zoom = d0.camera_zoom;
                        s.camera_turn = d0.camera_turn;
                        cx.saved = true;
                        d.borrow_mut().requests.push(DeskRequest::Camera(CameraRequest::Reset));
                        return Ok(Some("Camera reset to the default settings.".into()));
                    }
                    _ => {
                        let system = omc_rules::cameras::system_views(&s.camera_system, s.z_mode_cameras);
                        let Some(id) = find_view(&args.join(" "), &system) else {
                            return Ok(Some(format!("No view \"{}\". Type camera for the views.", args.join(" "))));
                        };
                        s.view = id;
                        cx.saved = true;
                        d.borrow_mut().requests.push(DeskRequest::Camera(CameraRequest::View(id)));
                        let name = omc_rules::cameras::camera_mode(id).map(view_label).unwrap_or("?");
                        return Ok(Some(format!("Camera: {name}.")));
                    }
                };
                cx.saved = true;
                d.borrow_mut().requests.push(DeskRequest::Camera(CameraRequest::Options));
                Ok(Some(said_now))
            },
        )
        .with_complete(|_, _| {
            let mut words: Vec<String> = ["cycle", "freelook", "clicklook", "reverse", "reset"].iter().map(|w| w.to_string()).collect();
            words.extend(omc_rules::cameras::short_view_choices().iter().map(|m| squeeze(view_label(m))));
            words
        }),
    );
    let d = desk.clone();
    let models: Vec<String> = PHYSICS_MODELS.iter().map(|m| format!("{} {}", m.id.as_str(), m.label)).collect();
    console.register(
        "physics",
        Command::new(Some("physics <model>"), &format!("the physics model: {} (restarts the race)", models.join(", ")), move |cx: &mut ConsoleCx, args, _| {
            let mut d = d.borrow_mut();
            let word = args.first().map(|w| w.to_lowercase()).unwrap_or_default();
            let Some(model) = PHYSICS_MODELS.iter().find(|m| m.id.as_str() == word) else {
                let ids: Vec<&str> = PHYSICS_MODELS.iter().map(|m| m.id.as_str()).collect();
                let now = if d.physics_setting == "auto" { format!("auto: {}", d.physics) } else { d.physics.clone() };
                return Ok(Some(usage(&format!("physics <{}>", ids.join("|")), format!("{now} ({})", physics_model(&d.physics).label))));
            };
            cx.settings.physics = model.id;
            cx.saved = true;
            d.restart(|_| {})?;
            Ok(Some(format!("Physics: {}.", model.label)))
        })
        .with_complete(|_, _| PHYSICS_MODELS.iter().map(|m| m.id.as_str().to_string()).collect()),
    );
    let d = desk.clone();
    console.register(
        "backdrop",
        Command::new(Some("backdrop <0|1>"), "the track's backdrop models on or off (restarts the race)", move |cx: &mut ConsoleCx, args, _| {
            let mut d = d.borrow_mut();
            let Some(on) = on_off(args.first()) else { return Ok(Some(usage("backdrop <0|1>", said(cx.settings.backdrops)))) };
            cx.settings.backdrops = on;
            cx.saved = true;
            d.restart(|_| {})?;
            Ok(Some(format!("Backdrop {}.", said(on))))
        }),
    );
    let d = desk.clone();
    console.register(
        "overlap",
        Command::new(Some("overlap <0|1>"), "the ground tiles' two-pixel overlap on or off, for this race (restarts it)", move |_, args, _| {
            let mut d = d.borrow_mut();
            let Some(on) = on_off(args.first()) else { return Ok(Some(usage("overlap <0|1>", said(d.tile_overlap)))) };
            let Some(r) = d.request.clone() else { return Err("This race was started from the command line: it cannot be started again from here.".into()) };
            d.requests.push(DeskRequest::Restart(Box::new(r), Some(on)));
            Ok(Some(format!("Overlap {}.", said(on))))
        }),
    );
    let d = desk.clone();
    console.register(
        "addbot",
        Command::new(Some("addbot [truck]"), "adds a computer opponent (restarts the race)", move |_, _, rest| {
            let mut d = d.borrow_mut();
            if d.free_roam() {
                return Ok(Some("Free roam has no opponents (freeroam 0 first).".into()));
            }
            if d.entrants.len() >= d.grid_slots.min(8) {
                return Ok(Some("The grid is full.".into()));
            }
            let Some(catalog) = d.catalog.clone() else { return Err("There is no truck list in this race.".into()) };
            let racing: Vec<String> = d.entrants.iter().map(|e| e.0.clone()).collect();
            let pick = if rest.is_empty() {
                catalog.trucks.iter().filter(|t| !t.hidden).find(|t| !racing.contains(&t.file)).or(catalog.trucks.first())
            } else {
                find_truck(&catalog, rest)
            };
            let Some(pick) = pick else { return Ok(Some(format!("No truck named {rest}."))) };
            if racing.contains(&pick.file) {
                return Ok(Some(format!("{} is already racing.", pick.name)));
            }
            let mut opponents: Vec<String> = d.bots().into_iter().map(|b| b.0).collect();
            opponents.push(pick.file.clone());
            d.restart(|r| r.opponents = opponents)?;
            Ok(Some(format!("Adding {}.", pick.name)))
        })
        .with_complete(truck_names(desk)),
    );
    let d = desk.clone();
    let dk = desk.clone();
    console.register(
        "kickbot",
        Command::new(Some("kickbot [n|name]"), "removes a computer opponent by its number in `bots` or its name, the last one by default (restarts the race)", move |_, _, rest| {
            let mut d = d.borrow_mut();
            let list = d.bots();
            if list.is_empty() {
                return Ok(Some("There are no computer opponents.".into()));
            }
            let w = rest.trim().to_uppercase();
            let out = if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
                w.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|i| list.get(i))
            } else if !w.is_empty() {
                list.iter().find(|(file, name)| name.to_uppercase() == w || bare(file) == bare(&w) || d.truck_name(file).to_uppercase().contains(&w))
            } else {
                list.last()
            };
            let Some(out) = out.cloned() else { return Ok(Some(format!("No opponent named {rest}."))) };
            let opponents: Vec<String> = list.iter().filter(|e| **e != out).map(|e| e.0.clone()).collect();
            d.restart(|r| r.opponents = opponents)?;
            Ok(Some(format!("Removing {}.", out.1)))
        })
        .with_complete(move |_, _| dk.borrow().bots().iter().map(|b| b.1.to_lowercase()).collect()),
    );
    // OMC-only debug overlay. Each new race starts with the line off.
    let tx = sim.clone();
    use crate::sim_thread::HeliPathMode;
    let current = std::cell::Cell::new(HeliPathMode::Off);
    const HELI_USAGE: &str = "helipath [0|1|2|off|direct|path]";
    console.register(
        "helipath",
        Command::new(Some(HELI_USAGE), "cycle helicopter preview (0 off, 1 direct, 2 full path)", move |_, args, _| {
            let mode = match (args.len(), args.first().map(|s| s.to_ascii_lowercase()).as_deref()) {
                (0, _) => match current.get() {
                    HeliPathMode::Off => HeliPathMode::Direct,
                    HeliPathMode::Direct => HeliPathMode::Path,
                    HeliPathMode::Path => HeliPathMode::Off,
                },
                (1, Some("0" | "off")) => HeliPathMode::Off,
                (1, Some("1" | "on" | "direct")) => HeliPathMode::Direct,
                (1, Some("2" | "path")) => HeliPathMode::Path,
                _ => return Ok(Some(usage(HELI_USAGE, format!("{:?}", current.get())))),
            };
            let _ = tx.send(crate::sim_thread::SimCommand::HeliPathMode(mode));
            current.set(mode);
            Ok(Some(format!("Helicopter preview {mode:?}.")))
        }),
    );
    let tx = sim.clone();
    console.register(
        "laps",
        Command::new(Some("laps <n>"), "sets the race's laps, from now on", move |_, args, _| {
            let Some(n) = args.first().and_then(|w| w.parse::<f64>().ok()).map(|v| v.trunc()).filter(|v| *v >= 1.0) else { return Ok(Some("Usage: laps <n>".into())) };
            let (rtx, rrx) = crossbeam_channel::bounded(1);
            let _ = tx.send(crate::sim_thread::SimCommand::Ask(omc_sim::session::Command::Laps(n), rtx));
            match rrx.recv_timeout(std::time::Duration::from_secs(2)) {
                Ok(omc_sim::session::CommandResult::Number(set)) if set > 0.0 => Ok(Some(format!("{set} laps."))),
                _ => Ok(Some("This race has no laps.".into())),
            }
        }),
    );
    let d = desk.clone();
    console.register(
        "finish",
        Command::new(None, "ends the race now: the times of the trucks still racing are worked out", move |_, _, _| {
            let mut d = d.borrow_mut();
            if d.free_roam() {
                return Ok(Some("Free roam has no race to finish.".into()));
            }
            if d.finishing {
                return Ok(Some("The race is finishing.".into()));
            }
            d.requests.push(DeskRequest::Finish);
            Ok(Some("Finishing.".into()))
        }),
    );
    let d = desk.clone();
    let dm = desk.clone();
    console.register(
        "map",
        Command::new(Some("map <sit>"), "changes the track, by its SIT's name or its title", move |_, _, rest| {
            let mut d = d.borrow_mut();
            if rest.is_empty() {
                return Ok(Some(usage("map <sit>", &d.track_file)));
            }
            load_track_by_name(&mut d, rest).map(Some)
        })
        .with_complete(move |_, _| {
            dm.borrow().catalog.as_ref().map(|c| c.tracks.iter().map(|t| sit_stem(&t.file).to_lowercase()).collect()).unwrap_or_default()
        }),
    );
    let d = desk.clone();
    let names = weather_names();
    let help = format!("changes the weather: {}", names.iter().enumerate().map(|(i, n)| format!("{i} {n}")).collect::<Vec<_>>().join(", "));
    console.register(
        "weather",
        Command::new(Some("weather <n|name>"), &help, move |_, args, _| {
            let mut d = d.borrow_mut();
            let names = weather_names();
            let Some(i) = args.first().and_then(|w| weather_index(w)) else {
                let now = d.weather.max(0) as usize;
                return Ok(Some(usage(&format!("weather <0-{}|{}>", names.len() - 1, names.join("|")), format!("{now} {}", names[now.min(names.len() - 1)]))));
            };
            d.requests.push(DeskRequest::Weather(i as i32));
            Ok(Some(format!("Weather: {}.", WEATHER_NAMES[i])))
        })
        .with_complete(|_, _| weather_names()),
    );
    let d = desk.clone();
    console.register(
        "skill",
        Command::new(Some("skill <n|level>"), "the opponents' difficulty: 0 rookie, 1 intermediate, 2 professional, 3 sonic (restarts the race)", move |cx: &mut ConsoleCx, args, _| {
            let mut d = d.borrow_mut();
            let Some(i) = args.first().and_then(|w| skill_index(w)) else { return Ok(Some(format!("Usage: skill <0-3|{}>", SKILLS.join("|")))) };
            // Sonic is Professional with the computer trucks driving as on a Sonic track (Options, Advanced).
            if i >= 2 {
                cx.settings.sonic_trucks = i == 3;
                cx.saved = true;
            }
            d.restart(|r| r.difficulty = i.min(2) as u32)?;
            Ok(Some(format!("Skill: {}.", SKILLS[i])))
        })
        .with_complete(|_, _| SKILLS.iter().map(|s| s.to_string()).collect()),
    );
    let d = desk.clone();
    console.register(
        "truck",
        Command::new(Some("truck <name>"), "changes your truck (restarts the race)", move |_, _, rest| {
            let mut d = d.borrow_mut();
            let catalog = d.catalog.clone();
            let pick = catalog.as_ref().filter(|_| !rest.is_empty()).and_then(|c| find_truck(c, rest));
            let Some(pick) = pick else {
                if !rest.is_empty() {
                    return Ok(Some(format!("No truck named {rest}.")));
                }
                let mine = d.entrants.get(d.player).map(|e| d.truck_name(&e.0)).unwrap_or_default();
                return Ok(Some(usage("truck <name>", mine)));
            };
            let opponents: Vec<String> = d.bots().into_iter().map(|b| b.0).filter(|f| *f != pick.file).collect();
            let file = pick.file.clone();
            d.restart(|r| {
                r.truck = file;
                r.opponents = opponents;
            })?;
            Ok(Some(format!("Truck: {}.", pick.name)))
        })
        .with_complete(truck_names(desk)),
    );
    let d = desk.clone();
    console.register(
        "freeroam",
        Command::new(Some("freeroam <0|1>"), "free roam on or off (restarts the race)", move |_, args, _| {
            let mut d = d.borrow_mut();
            let on = match args.first().copied() {
                Some("1") => true,
                Some("0") => false,
                _ => return Ok(Some(usage("freeroam <0|1>", if d.free_roam() { 1 } else { 0 }))),
            };
            if !on && d.free_roam_only {
                return Ok(Some("This track has no checkpoints: free roam only.".into()));
            }
            d.restart(|r| r.free_roam = on)?;
            Ok(Some(format!("Free roam {}.", said(on))))
        }),
    );
    let d = desk.clone();
    console.register(
        "exit",
        Command::new(None, "closes the console", move |_, _, _| {
            d.borrow_mut().requests.push(DeskRequest::CloseConsole);
            Ok(None)
        }),
    );
    let d = desk.clone();
    console.register(
        "restart",
        Command::new(None, "starts the race again", move |_, _, _| {
            d.borrow_mut().restart(|_| {})?;
            Ok(None)
        }),
    );
    let d = desk.clone();
    console.register(
        "quit",
        Command::new(None, "leaves the race for the Races screen", move |_, _, _| {
            d.borrow_mut().requests.push(DeskRequest::Quit);
            Ok(None)
        }),
    );
    let d = desk.clone();
    console.register(
        "tourney",
        Command::new(Some("tourney [next|prev|goto <n>]"), "the tournament's events: the status, or another event (one passed over scores nothing)", move |_, args, _| {
            let mut d = d.borrow_mut();
            let Some(run) = d.tournament.clone() else { return Ok(Some("No tournament is under way. Start one from the Races screen.".into())) };
            let list = run
                .events
                .iter()
                .enumerate()
                .map(|(i, e)| format!("{} {}. {}{}", if i == run.current { ">" } else { " " }, i + 1, e.name, if e.points.is_some() { " (run)" } else if e.skipped { " (passed over)" } else { "" }))
                .collect::<Vec<_>>()
                .join("\n");
            let to = match (args.first().copied(), args.get(1)) {
                (Some("next"), _) => Some(run.current as i64 + 1),
                (Some("prev"), _) => Some(run.current as i64 - 1),
                (Some("goto"), Some(n)) => n.parse::<i64>().ok().map(|n| n - 1),
                _ => None,
            };
            let Some(to) = to else { return Ok(Some(format!("{}\n{list}\nUsage: tourney [next|prev|goto <n>]", run.name))) };
            if to < 0 || to as usize > run.events.len() {
                return Ok(Some(format!("The tournament has events 1 to {}.", run.events.len())));
            }
            d.requests.push(DeskRequest::Tourney(to as usize));
            Ok(Some(match run.events.get(to as usize) {
                Some(e) => format!("Event {}: {}.", to + 1, e.name),
                None => "The tournament is over.".into(),
            }))
        })
        .with_complete(|_, _| vec!["next".into(), "prev".into(), "goto".into()]),
    );
}

fn truck_names(desk: &SharedDesk) -> impl Fn(&ConsoleCx, &str) -> Vec<String> + 'static {
    let d = desk.clone();
    move |_, _| d.borrow().catalog.as_ref().map(|c| c.trucks.iter().filter(|t| !t.hidden).map(|t| bare(&t.file).to_lowercase()).collect()).unwrap_or_default()
}

/// `loadTrackByName`, as `map` and GOLD's Ctrl+L use it: the race again on another track.
pub fn load_track_by_name(d: &mut Desk, name: &str) -> Result<String, String> {
    let Some(catalog) = d.catalog.clone() else { return Err("There is no track list in this race.".into()) };
    let Some(track) = find_track(&catalog, name) else { return Ok(format!("No track named {}.", sit_stem(name.trim()))) };
    let Some(req) = d.request.clone() else { return Err("This race was started from the command line: it cannot be started again from here.".into()) };
    d.requests.push(DeskRequest::Restart(Box::new(request_for_track(&req, track)), None));
    Ok(format!("Loading {name}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_weathers_and_skills() {
        assert_eq!(on_off(Some(&"ON")), Some(true));
        assert_eq!(on_off(Some(&"0")), Some(false));
        assert_eq!(on_off(Some(&"maybe")), None);
        assert_eq!(weather_names()[3], "densefog");
        assert_eq!(weather_index("4"), Some(4));
        assert_eq!(weather_index("dense"), Some(3));
        assert_eq!(weather_index("9"), None);
        assert_eq!(skill_index("son"), Some(3));
        assert_eq!(skill_index("1"), Some(1));
        assert_eq!(skill_index("7"), None);
    }

    #[test]
    fn helipath_cycles_and_accepts_explicit_states_only_during_a_race() {
        let mut c: Console<ConsoleCx> = Console::new(Vec::new(), None);
        let (tx, rx) = crossbeam_channel::unbounded();
        register(&mut c, &SharedDesk::default(), false, tx);
        let strings = omc_rules::strings::Strings::default();
        let tr = omc_ui::panels::widgets::Tr(&strings);
        let mut cx = ConsoleCx::default();
        use crate::sim_thread::HeliPathMode::{Direct, Off, Path};
        for (args, expected) in [
            ("", Direct), ("", Path), ("", Off), ("on", Direct), ("1", Direct), ("2", Path),
            ("off", Off), ("direct", Direct), ("PATH", Path), ("0", Off),
        ] {
            c.run(&mut cx, &format!("helipath {args}"), &tr);
            assert!(matches!(rx.try_recv(), Ok(crate::sim_thread::SimCommand::HeliPathMode(on)) if on == expected));
        }
        c.run(&mut cx, "helipath invalid", &tr);
        unregister(&mut c);
        c.run(&mut cx, "helipath", &tr);
        assert!(rx.is_empty());
    }

    #[test]
    fn a_command_that_restarts_leaves_the_changed_request() {
        let desk: SharedDesk = Rc::new(RefCell::new(Desk { entrants: vec![("BIGFOOT.TRK".into(), "Sam".into()), ("GRAVEDIG.TRK".into(), "Rex".into())], ..Default::default() }));
        let mut c: Console<ConsoleCx> = Console::new(Vec::new(), None);
        let (tx, _rx) = crossbeam_channel::unbounded();
        register(&mut c, &desk, false, tx);
        let strings = omc_rules::strings::Strings::default();
        let t = omc_ui::panels::widgets::Tr(&strings);
        let mut cx = ConsoleCx::default();
        c.run(&mut cx, "restart", &t);
        assert!(desk.borrow().requests.is_empty(), "no request: started from the command line");
        desk.borrow_mut().request = Some(RaceRequest { track: "TPARK.SIT".into(), mode: "circuit".into(), laps: 3, difficulty: 1, opponents: vec!["GRAVEDIG.TRK".into()], weather: None, free_roam: false, truck: "BIGFOOT.TRK".into(), setup: None, demo: false, spectator: false, tournament: false, ai_speed: None, drag: None, net: None, game_mode: String::new() });
        c.run(&mut cx, "kickbot", &t);
        c.run(&mut cx, "skill sonic", &t);
        c.run(&mut cx, "weather rain", &t);
        let r = desk.borrow().requests.clone();
        assert!(matches!(&r[0], DeskRequest::Restart(req, None) if req.opponents.is_empty()));
        assert!(matches!(&r[1], DeskRequest::Restart(req, None) if req.difficulty == 2));
        assert!(cx.settings.sonic_trucks && cx.saved);
        assert_eq!(r[2], DeskRequest::Weather(4));
    }

    #[test]
    fn camera_finds_a_view_by_number_or_name_the_camera_keys_first() {
        let omtm2 = omc_rules::cameras::system_views("omtm2", false);
        let mtm1 = omc_rules::cameras::system_views("mtm1", false);
        assert_eq!(find_view("2", &omtm2), Some(2));
        assert_eq!(find_view("99", &omtm2), None);
        assert_eq!(find_view("cockpit", &omtm2), Some(0));
        assert_eq!(find_view("goodyear", &omtm2), Some(13));
        // Chase Far is MTM2's and MTM1's: the one the Camera key reaches wins.
        let far_mtm1 = find_view("chase far", &mtm1).unwrap();
        assert!(mtm1.contains(&far_mtm1), "{far_mtm1}");
        assert_eq!(find_view("mtm1 chase far", &omtm2), Some(12));
        assert_eq!(find_view("zzz", &omtm2), None);
    }

    #[test]
    fn camera_changes_the_settings_and_asks_the_race_to_follow() {
        let desk: SharedDesk = Rc::new(RefCell::new(Desk::default()));
        let mut c: Console<ConsoleCx> = Console::new(Vec::new(), None);
        let (tx, _rx) = crossbeam_channel::unbounded();
        register(&mut c, &desk, false, tx);
        let strings = omc_rules::strings::Strings::default();
        let t = omc_ui::panels::widgets::Tr(&strings);
        let mut cx = ConsoleCx::default();
        c.run(&mut cx, "camera", &t);
        assert!(desk.borrow().requests.is_empty() && !cx.saved, "the status changes nothing");
        c.run(&mut cx, "camera blimpcam", &t);
        c.run(&mut cx, "camera cycle short", &t);
        c.run(&mut cx, "camera freelook 0", &t);
        c.run(&mut cx, "camera clicklook on", &t);
        c.run(&mut cx, "camera reverse 1", &t);
        c.run(&mut cx, "camera reverse", &t);
        assert_eq!(cx.settings.view, 3);
        assert!(cx.settings.short_view_cycle && !cx.settings.free_look && cx.settings.free_look_drag && cx.settings.free_look_invert && cx.saved);
        c.run(&mut cx, "camera reset", &t);
        let d = omc_rules::settings::Settings::default();
        assert!(cx.settings.short_view_cycle == d.short_view_cycle && cx.settings.free_look == d.free_look && cx.settings.free_look_drag == d.free_look_drag && cx.settings.free_look_invert == d.free_look_invert);
        use CameraRequest as C;
        let r = desk.borrow().requests.clone();
        assert_eq!(r, [C::View(3), C::Options, C::Options, C::Options, C::Options, C::Reset].map(DeskRequest::Camera).to_vec());
    }
}
