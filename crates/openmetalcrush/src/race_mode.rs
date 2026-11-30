//! The race screen's side of the extension modes, ported from OpenMTM2 `src/ui/screens/race.js` (its `extension`
//! parts): the mode resolved for the race and its race data (`prepareExtensionRace`), the HUD's rows, messages and
//! sounds from the mode's state each frame (`showExtension`), the labels over the trucks and their colours
//! (`truckLabels`, `extensionMarks`), the finder's target, and Time Attack (`createTimeAttack`: the laps sampled, the
//! ghost kept with the player's data by track, the split and lap messages, End Race banking the best lap).
//!
//! The map's marks and points (`extensionMapMarks`, `extensionMapPoints`) are handed to the HUD with the board; the
//! arrow, Time Attack's drawn ghost and what a mode draws are `race_scene`'s.

use omc_rules::extensions::race_loader::{self as rl, HudMemory, HudRace, HudRaceTruck};
use omc_rules::extensions::time_attack::{ghost_from_text, ghost_key, ghost_text, GhostFrame, GhostNames, GhostPose, LapRow, TimeAttack, TimeAttackEvent};
use omc_rules::extensions::{self as ext, Manifest};
use omc_rules::hall_of_fame::HallEntry;
use omc_rules::race_setup::format_race_time;
use omc_sim::session::RaceView;
use serde_json::Value;

/// A cell of the board as coloured pieces (text, colour where not the panel's).
pub type Cell = Vec<(String, Option<[u8; 3]>)>;

/// What the HUD draws of the mode this frame.
#[derive(Debug, Clone, Default)]
pub struct ModeHud {
    /// The timing board's rows (a third cell is the place's middle column); none keeps the race's own.
    pub rows: Option<Vec<Vec<String>>>,
    /// The mode's state, for the labels over the trucks (`extensionTruckLabels` over the race's own labels).
    pub state: Option<Value>,
    /// Each truck's label colour (`extensionTruckMarks`): its label drawn in it (name-tag-style.js).
    pub marks: Vec<Option<[u8; 3]>>,
    /// Each truck's colour on the map and whether it is marked with the arrow (`extensionMapMarks`), and the other
    /// things the mode marks there (`extensionMapPoints`: the ball).
    pub map_marks: Vec<Option<([u8; 3], bool)>>,
    pub map_points: Vec<([f64; 3], [u8; 3])>,
    /// The mode plays on the track's own race (`keepsRace`): its checkpoints are on the map.
    pub keeps_race: bool,
    /// The board's cells as coloured pieces (Combat's, Deathmatch's: `rows` as `[{ text, color }]`), row by row.
    pub pieces: Option<Vec<Vec<Cell>>>,
}

/// One frame's news from the mode: lines for the caption, and sounds by truck (`horn`, `yeehaw`).
#[derive(Debug, Default)]
pub struct ModeNews {
    pub flashes: Vec<String>,
    pub sounds: Vec<(&'static str, usize)>,
    /// Time Attack's ghost to keep, under its key, when a lap beat it.
    pub save_ghost: Option<(String, String)>,
    /// The trucks whose dents come out (Combat's repairs, Deathmatch's trucks back whole: `hud`'s `repaired`).
    pub repaired: Vec<usize>,
}

/// The extension a race plays, made when the race is built.
pub struct RaceMode {
    pub manifest: &'static Manifest,
    /// What the scene and a replay draw again (`dress`): read by the render side's scene adapters
    /// (render/extensions/loader.js, `race_scene`).
    pub dress: Option<Value>,
    memory: HudMemory,
    time_attack: Option<TimeAttack>,
    ghost_key: String,
    track: (String, String),
    truck: String,
    driver: String,
    difficulty: u32,
    /// The mode's last state, for the end.
    last: Option<Value>,
    /// Combat's HUD memory: the watched truck crawls (`memory.crawl`).
    crawl: bool,
}

/// `#rrggbb` as a colour.
fn colour(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    (h.len() == 6).then_some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

impl RaceMode {
    /// The mode for a race: `ghost` the stored Time Attack ghost's text for the track, if any (`userData`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(manifest: &'static Manifest, dress: Option<Value>, net: bool, track: (&str, &str), truck: (&str, &str), driver: &str, difficulty: u32, ghost: Option<&str>) -> RaceMode {
        // Time Attack: the player alone against their best lap's ghost, kept with the player's data by track.
        let time_attack = (manifest.id == "time-attack" && !net).then(|| {
            TimeAttack::new(
                ghost_from_text(ghost),
                GhostNames { track: track.0.into(), track_name: track.1.into(), truck: truck.0.into(), truck_name: truck.1.into(), driver: driver.into() },
            )
        });
        RaceMode {
            manifest,
            dress,
            memory: HudMemory::default(),
            time_attack,
            ghost_key: ghost_key(track.0),
            track: (track.0.into(), track.1.into()),
            truck: truck.0.into(),
            driver: driver.into(),
            difficulty,
            last: None,
            crawl: false,
        }
    }

    /// The key Time Attack's ghost is kept under, for a race that plays it.
    pub fn ghost_key_of(manifest: &Manifest, track_file: &str) -> Option<String> {
        (manifest.id == "time-attack").then(|| ghost_key(track_file))
    }

    /// One frame (`showExtension`, `timeAttackFrame`): `view` the race's, `pose` the player's truck, `names` the
    /// entrants' drivers, `watched` the truck the HUD is for.
    pub fn frame(&mut self, view: &RaceView, pose: Option<GhostPose>, names: &[String], watched: usize, t: rl::Tr<'_>) -> (ModeHud, ModeNews) {
        let mut news = ModeNews::default();
        let state = view.extension.as_ref();
        if state.is_some() {
            self.last = state.cloned();
        }
        let race = HudRace {
            started: view.started,
            laps: view.laps,
            clock: view.clock,
            gap: view.gap.map(|(k, s)| (matches!(k, omc_sim::timing::GapKind::Lead), s)),
            trucks: view.trucks.iter().map(|r| HudRaceTruck { place: r.place, lap: r.lap, lap_time: r.lap_time, best: r.best, finished: r.finished, race_time: r.race_time, score: r.score }).collect(),
        };
        let mut hud = ModeHud::default();
        let pieces = |cells: &[omc_rules::extensions::combat_race::Piece]| cells.iter().map(|p| (p.text.clone(), p.color.and_then(colour))).collect::<Vec<_>>();
        if let Some(rich) = rl::extension_hud_rich(state, &race, names, t, watched, &self.memory, self.crawl) {
            // Combat and Deathmatch: the board's values in colour, the dents that come out, the crawl remembered.
            self.crawl = rich.crawl;
            news.repaired = rich.repaired;
            hud.pieces = rich.pieces.map(|rows| rows.iter().map(|r| r.iter().map(|c| pieces(c)).collect()).collect());
            self.memory = rich.view.memory;
            news.flashes.extend(rich.view.flashes);
            news.sounds.extend(rich.view.sounds.iter().map(|s| (s.kind, s.truck)));
            hud.rows = rich.view.rows;
        } else if let Some(v) = rl::extension_hud(state, &race, names, t, watched, &self.memory) {
            self.memory = v.memory;
            news.flashes.extend(v.flashes);
            news.sounds.extend(v.sounds.iter().map(|s| (s.kind, s.truck)));
            hud.rows = v.rows;
        }
        hud.state = state.cloned();
        hud.marks = rl::extension_truck_marks(state, names.len()).into_iter().map(|c| c.and_then(|c| colour(&c))).collect();
        hud.map_marks = rl::extension_map_marks(state, names.len()).into_iter().map(|m| m.and_then(|m| Some((colour(&m.color)?, m.arrow)))).collect();
        hud.map_points = rl::extension_map_points(state).into_iter().map(|(p, c)| (p, colour(&c).unwrap_or([255, 255, 255]))).collect();
        hud.keeps_race = self.manifest.keeps_race;
        if let (Some(ta), Some(rt), Some(pose)) = (self.time_attack.as_mut(), view.trucks.first(), pose) {
            let row = LapRow { laps: rt.laps, lap_time: rt.lap_time, last_lap: rt.last_lap, checkpoint: rt.checkpoint };
            let signed = |s: f64| format!("{}{:.2}", if s < 0.0 { "-" } else { "+" }, s.abs());
            match ta.frame(&pose, &row) {
                Some(TimeAttackEvent::Split { gap, .. }) => news.flashes.push(t("Ghost <<1>>", &[&signed(gap)])),
                Some(TimeAttackEvent::Lap { time, best }) => {
                    news.flashes.push(if best { t("New best lap: <<1>>", &[&format_race_time(time)]) } else { t("Lap: <<1>>", &[&format_race_time(time)]) });
                    if best {
                        if let Some(text) = ghost_text(ta.ghost()) {
                            news.save_ghost = Some((self.ghost_key.clone(), text));
                        }
                    }
                }
                None => {}
            }
        }
        (hud, news)
    }

    /// The ghost's pose for the player's lap time, or none (`ghostPose`; drawn by `race_scene`).
    pub fn ghost_pose(&self, lap_time: f64) -> Option<GhostFrame> {
        self.time_attack.as_ref()?.ghost_pose(lap_time)
    }

    /// End Race in Time Attack (`bankTimeAttack`): the best lap driven to the Hall of Fame (mode `timeattack`), once.
    pub fn bank(&mut self, date: &str) -> Option<HallEntry> {
        let ta = self.time_attack.take()?;
        let best = ta.laps().iter().copied().fold(f64::INFINITY, f64::min);
        if !best.is_finite() {
            return None;
        }
        Some(HallEntry {
            name: self.driver.clone(),
            truck: self.truck.clone(),
            track: self.track.0.clone(),
            track_name: self.track.1.clone(),
            mode: "timeattack".into(),
            difficulty: self.difficulty as i32,
            laps: 1,
            points: 0.0,
            time: best,
            fastest_lap: best,
            date: date.into(),
        })
    }

    /// Whether the race starts with the drivers' names over the trucks (`namesMode`): an extension's race does, unless
    /// its manifest or its "names" setting says no.
    pub fn names_on(manifest: &Manifest, extensions: &serde_json::Map<String, Value>) -> bool {
        omc_rules::extension_settings::settings_for_extension(extensions, manifest.id).get("names").and_then(Value::as_bool).unwrap_or(manifest.names)
    }
}

/// The race a party mode that does not keep the track's brings with its runtime (race.js `race: gameMode && !keepsRace
/// ? { checkpoints: [], laps: 1, mode: "circuit" }`): no checkpoints, one lap.
pub fn own_race(init: &mut omc_sim::SessionInit) {
    if let Some(r) = init.race.as_mut() {
        r.checkpoints.clear();
        r.laps = Some(1.0);
        r.mode = Some("circuit".into());
        r.race_rules = None;
        r.lane_course = None;
        r.cpx_courses = None;
    }
}

/// Wheels damage's news for the player (race.js `looseWheelsFrame`): a wheel or an axle off, the pit crew at work, the
/// wheels back. (Its dents and the pit crew's repair are the simulation thread's: `truck_damage::SimDamage::wheels`.)
#[derive(Debug, Default)]
pub struct WheelsNews {
    wheels_seen: u64,
    pit_shown: bool,
    repairs_seen: Vec<Option<u64>>,
}

impl WheelsNews {
    /// The lines for the caption from Wheels damage's view (`r.wheels`).
    pub fn frame(&mut self, state: &Value, t: rl::Tr<'_>) -> Vec<String> {
        use omc_rules::extensions::loose_wheels::{TEXT_AXLE, TEXT_BACK, TEXT_OFF, TEXT_OFF_AUTO, TEXT_PIT};
        let mut out = Vec::new();
        let mine = state.get("trucks").and_then(|t| t.get(0));
        for e in state.get("log").and_then(Value::as_array).map_or(&[][..], |a| a.as_slice()) {
            let id = e.get("id").and_then(Value::as_u64).unwrap_or(0);
            if id <= self.wheels_seen {
                continue;
            }
            self.wheels_seen = id;
            if e.get("truck").and_then(Value::as_u64) != Some(0) {
                continue;
            }
            let back = mine.and_then(|m| m.get("back")).and_then(Value::as_f64);
            out.push(if e.get("axle").and_then(Value::as_f64).is_some_and(|a| a >= 0.0) {
                t(TEXT_AXLE, &[])
            } else if let Some(b) = back {
                t(TEXT_OFF_AUTO, &[&format!("{}", b.ceil() as i64)])
            } else {
                t(TEXT_OFF, &[])
            });
        }
        for (i, truck) in state.get("trucks").and_then(Value::as_array).map_or(&[][..], |a| a.as_slice()).iter().enumerate() {
            let repairs = truck.get("repairs").and_then(Value::as_u64).unwrap_or(0);
            if self.repairs_seen.len() <= i {
                self.repairs_seen.resize(i + 1, None);
            }
            if i == 0 && self.repairs_seen[i].is_some_and(|r| repairs > r) {
                out.push(t(TEXT_BACK, &[]));
            }
            self.repairs_seen[i] = Some(repairs);
        }
        let pit = mine.and_then(|m| m.get("pit")).and_then(Value::as_f64);
        if let (Some(p), false) = (pit, self.pit_shown) {
            out.push(t(TEXT_PIT, &[&format!("{}", p.ceil() as i64)]));
        }
        self.pit_shown = pit.is_some();
        out
    }
}

/// The mode a race from the menus plays (race.js `resolveRaceExtension`), of those ported; none in a demo.
pub fn resolve(game_mode: &str, track: &omc_rules::catalog::CatalogTrack, demo: bool) -> Option<&'static Manifest> {
    if demo {
        return None;
    }
    rl::resolve_race_extension(game_mode, track).filter(|e| ext::is_ported(e.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_team_colour_as_rgb() {
        assert_eq!(colour("#ff4436"), Some([0xff, 0x44, 0x36]));
        assert_eq!(colour("red"), None);
    }
}
