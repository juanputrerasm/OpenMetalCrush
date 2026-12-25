//! Save race and Load race, ported from OpenMTM2 `src/game/saved-race.js`: Monster Truck Madness 2's saved game
//! (`*.mtm`, MONSTER_EXE_ANALYSIS.md 16, "Saved games"; the format is OpenPhotex's `mtm::saved_game`). A race in
//! progress: who races in which truck and Garage setup, the weather, and the whole situation as a SIT, the level's
//! own with its trucks as they are now and the race clock.
//!
//! `saved_game_bytes` makes the file from the simulation's saved race (omc-sim `Session::saved_race`, here as
//! `SavedRaceState`), the level's SIT text and the race's entrants; `read_saved_game` turns a file back into a race
//! to start and the state to put back into it. The port keeps the checkpoint times of the lap being run only, and
//! leaves the level's objects where its own SIT has them.
//!
//! Departures from the JS, both where Rust has no `undefined` or `null`:
//! - A saved race with no `$racetime` line reads back with a NaN `clock` and `start_time` (JS `undefined`); the
//!   simulation's restore ignores a value that is not finite, as the JS one does.
//! - The JS keeps `null` for a truck whose SIT record is missing (a damaged file); `SavedRaceState::trucks` has no
//!   holes, as omc-sim's `SavedRace` has none, so the list ends before the first such truck.
//!
//! The error messages are the JS's English tags; the caller looks them up in its message table (`Strings::tr`), as
//! the JS `msg` does.

use crate::catalog::{CatalogTrack, CatalogTruck};
use crate::profile::{Garage, DEFAULT_EVO_GARAGE};
use crate::race_setup::Entrant;
use crate::truck_files::{listed_truck, trk_twin};
use openphotex::mtm::saved_game::{parse_mtm2_saved_game, write_mtm2_saved_game, Mtm2SavedCpxTruck, Mtm2SavedGame, Mtm2SavedTruck};
use openphotex::mtm::sit::parse_mtm_sit_text;
use openphotex::mtm::write::{replace_sit_vehicles, sit_triple, Mtm2SitTruck, Mtm2SitTruckState};
use std::collections::HashSet;

/// The world a SIT's feet wrap into, `parseMtmSit`'s default.
const WORLD_FT: f64 = 8192.0;

/// A computer truck's Garage setup, which the race does not change (profile.js DEFAULT_GARAGE's figures).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuSetup {
    pub tire_cut: u8,
    pub suspension: u8,
    pub transfer: i32,
}

/// `CPU_SETUP`.
pub const CPU_SETUP: CpuSetup = CpuSetup { tire_cut: 1, suspension: 1, transfer: 1500 };

/// One truck of a saved race, field for field omc-sim's `SavedTruck`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedTruckState {
    pub pos: [f64; 3],
    pub bvel: [f64; 3],
    pub euler: [f64; 3],
    pub rates: [f64; 3],
    pub gear: i32,
    pub autopilot: bool,
    pub cnumber: usize,
    pub progress: f64,
    pub laps: u32,
    pub pass_count: u32,
    pub finished: bool,
    pub checkpoint: usize,
    pub race_time: f64,
    pub fastest_lap: f64,
    pub splits: Vec<f64>,
    pub lap_times: Vec<f64>,
}

/// The race as the saved game keeps it, field for field omc-sim's `SavedRace`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SavedRaceState {
    pub clock: f64,
    pub start_time: f64,
    pub trucks: Vec<SavedTruckState>,
    /// A .CPX race's state: each truck's penalties (ms) and the course it follows.
    pub cpx: Option<Vec<(f64, i64)>>,
}

/// A saved game read for the port (`readSavedGame`'s value).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedRace {
    pub track: CatalogTrack,
    /// The player's truck, its catalog `file`.
    pub truck: String,
    /// The opponents' catalog `file`s, at most 7.
    pub opponents: Vec<String>,
    pub laps: u32,
    pub weather: u32,
    /// The player's Garage setup (tire cut, suspension, transfer; the rest the defaults).
    pub setup: Option<Garage>,
    /// The simulation's restore value, in the race's order (the player first, then each opponent once).
    pub saved: SavedRaceState,
    /// Each truck's crash code, in the same order.
    pub damage: Vec<u32>,
}

/// What `saved_game_bytes` takes (`savedGameBytes`'s argument).
#[derive(Debug, Clone, Copy)]
pub struct SaveRace<'a> {
    pub track: &'a CatalogTrack,
    pub tracks: &'a [CatalogTrack],
    pub laps: u32,
    pub weather: u32,
    /// The race's entrants in race order (only `file` and `player` are read).
    pub entrants: &'a [Entrant],
    /// The player's Garage setup; the computer's when `None`.
    pub setup: Option<&'a Garage>,
    /// The simulation's saved race.
    pub saved: &'a SavedRaceState,
    /// `damage[i]`: truck i's crash code (0 when missing).
    pub damage: &'a [u32],
    /// The level's own SIT.
    pub sit_text: &'a str,
}

/// `bare`: the file name without its folders, upper case.
fn bare(file: &str) -> String {
    file.rsplit(['\\', '/']).next().unwrap_or("").to_uppercase()
}

/// `(t.game ?? "MTM2") === "MTM2"`: an empty game stands for a missing one.
fn is_mtm2(t: &CatalogTrack) -> bool {
    t.game.is_empty() || t.game == "MTM2"
}

/// The tracks the game's race index counts: MTM2's, Torture Pit and track format version 6 tracks left out.
fn counted(tracks: &[CatalogTrack]) -> impl Iterator<Item = &CatalogTrack> {
    tracks.iter().filter(|t| is_mtm2(t) && bare(&t.file) != "WAR.SIT" && t.format_version != Some(6))
}

/// The race's index as the game numbers it: its place among the Monster Truck Madness 2 tracks in the catalog's
/// order, the order the archives were found in, Torture Pit left out unless unlocked (MONSTER_EXE_ANALYSIS.md 3). 0
/// when the track is not one of them (another game's, or a track format version 6 track, which is in no list the
/// game makes, docs/EXTENSIONS.md). `raceIndexOf`.
pub fn race_index_of(track: &CatalogTrack, tracks: &[CatalogTrack]) -> usize {
    let file = bare(&track.file);
    counted(tracks).position(|t| t.path == track.path || bare(&t.file) == file).unwrap_or(0)
}

/// A truck's file as the game's saves name it: a destructible truck's `.TRK` twin (`savedTruck`).
fn saved_truck(file: &str) -> String {
    trk_twin(&bare(file))
}

/// A JS number as a whole count: `Math.trunc`, negatives and NaN as 0.
fn count(v: f64) -> u32 {
    if v.is_finite() && v > 0.0 { v.trunc() as u32 } else { 0 }
}

/// The saved game's bytes. `Err` when the level's SIT has no vehicles section or the text cannot be written in
/// windows-1252. `savedGameBytes`.
pub fn saved_game_bytes(race: &SaveRace) -> Result<Vec<u8>, String> {
    let own = parse_mtm_sit_text(race.sit_text, &race.track.file, WORLD_FT);
    let grid: Vec<_> = own.trucks.iter().filter(|t| t.player_slot != Some(true)).collect();
    let entrant_file = |i: usize| race.entrants.get(i).map(|e| saved_truck(&e.file)).filter(|f| !f.is_empty());
    let vehicles: Vec<Mtm2SitTruck> = race
        .saved
        .trucks
        .iter()
        .enumerate()
        .map(|(i, v)| Mtm2SitTruck {
            truck_file: Some(entrant_file(i).unwrap_or_else(|| "POWERBIG.TRK".into())),
            position: sit_triple(v.pos),
            orient: sit_triple(v.euler),
            course_to_follow: Some(
                grid.get(i).and_then(|t| t.course_to_follow).or_else(|| grid.first().and_then(|t| t.course_to_follow)).unwrap_or(2.0),
            ),
            state: Some(Mtm2SitTruckState {
                bvel: v.bvel,
                rates: v.rates,
                gear: v.gear as f64,
                autopilot: if v.autopilot { 1.0 } else { 0.0 },
                cnumber: v.cnumber as f64,
                damage_code: Some(race.damage.get(i).copied().unwrap_or(0) as f64),
                segments: v.progress,
                laps: v.laps as f64,
                staged: Some(v.pass_count as f64),
                finished: if v.finished { 1.0 } else { 0.0 },
                next_checkpoint: v.checkpoint as f64,
                total_race_time: v.race_time,
                fastest_lap: v.fastest_lap,
                lap_times: v.lap_times.clone(),
                checkpoint_times: (0..20).map(|lap| if lap == v.laps as usize { v.splits.clone() } else { Vec::new() }).collect(),
                ..Default::default()
            }),
        })
        .collect();
    let sit = replace_sit_vehicles(race.sit_text, &vehicles, Some(&[race.saved.clock, race.saved.start_time, 0.0]))?;
    let player = race.entrants.iter().find(|e| e.player).or(race.entrants.first());
    let cpu = |file: &str| Mtm2SavedTruck {
        file: saved_truck(file),
        tire_cut: CPU_SETUP.tire_cut as f64,
        suspension: CPU_SETUP.suspension as f64,
        transfer: CPU_SETUP.transfer as f64,
    };
    let trucks = race
        .entrants
        .iter()
        .map(|e| match (e.player, race.setup) {
            (true, Some(g)) => Mtm2SavedTruck {
                file: saved_truck(&e.file),
                tire_cut: g.tire_cut as f64,
                suspension: g.suspension as f64,
                transfer: g.transfer_setting as f64,
            },
            _ => cpu(&e.file),
        })
        .collect();
    // Community Patch 4 2.0.52.4's blocks (CP4_ENGINE_UPDATES.md 11): the `.SI3`'s name, and a `.CPX` race's state.
    let si3 = race.track.file.to_uppercase().ends_with(".SI3").then(|| race.track.file.to_uppercase());
    write_mtm2_saved_game(&Mtm2SavedGame {
        player_truck: player.map(|e| saved_truck(&e.file)).unwrap_or_default(),
        race_index: race_index_of(race.track, race.tracks) as f64,
        laps: race.laps as f64,
        trucks,
        weather: race.weather as f64,
        sit,
        si3,
        cpx_state: race
            .saved
            .cpx
            .as_ref()
            .map(|c| c.iter().map(|&(penalty_ms, course)| Mtm2SavedCpxTruck { penalty_ms, course: course as f64 }).collect()),
    })
}

/// The track of `tracks` a saved game was saved on. The SIT it holds says which, for every game's tracks: by the track's
/// name and level, else the name, else the level where one track alone has it. Of several alike, Monster Truck Madness
/// 2's go first, then the one of the SIT's race type and track length, then the one at the game's own index. That index
/// counts Monster Truck Madness 2's tracks only (0 for any other), so by itself it settles nothing but a SIT that names
/// neither: another track is never started in place of one that is not installed. `savedTrack`.
fn saved_track<'a>(
    game: &Mtm2SavedGame, name: Option<&str>, level: &str, type_code: Option<f64>, length: Option<f64>, tracks: &'a [CatalogTrack],
) -> Option<&'a CatalogTrack> {
    // A `.SI3` track is named by CP4's `@si3` line.
    if let Some(si3) = game.si3.as_deref().filter(|s| !s.is_empty()) {
        if let Some(t) = tracks.iter().find(|t| is_mtm2(t) && bare(&t.file) == bare(si3)) {
            return Some(t);
        }
    }
    let i = game.race_index;
    let indexed = if i >= 0.0 && i.fract() == 0.0 { counted(tracks).nth(i as usize) } else { None };
    let name = name.unwrap_or("").trim().to_uppercase();
    let level = bare(level);
    if name.is_empty() && level.is_empty() {
        return indexed;
    }
    let named = |t: &CatalogTrack| !name.is_empty() && t.name.trim().to_uppercase() == name;
    let on_level = |t: &CatalogTrack| !level.is_empty() && bare(&t.level) == level;
    let pick = |test: &dyn Fn(&CatalogTrack) -> bool| tracks.iter().filter(|t| test(t)).collect::<Vec<_>>();
    let mut alike = pick(&|t| named(t) && on_level(t));
    if alike.is_empty() {
        alike = pick(&named);
    }
    if alike.is_empty() {
        alike = pick(&on_level);
        if alike.len() != 1 {
            return None;
        }
    }
    let narrow = |alike: &mut Vec<&'a CatalogTrack>, test: &dyn Fn(&CatalogTrack) -> bool| {
        if alike.iter().any(|t| test(t)) {
            alike.retain(|t| test(t));
        }
    };
    narrow(&mut alike, &is_mtm2);
    narrow(&mut alike, &|t| Some(t.type_code) == type_code && t.track_length == length);
    indexed.filter(|x| alike.iter().any(|t| std::ptr::eq(*t, *x))).or(alike.first().copied())
}

/// A saved game read for the port, in the race's order (the player first, then each opponent once, as the race's
/// entrants are made). `Err` with a message the player can read when the file is not a saved game, or names a track
/// or truck the install does not have. `readSavedGame`.
pub fn read_saved_game(bytes: &[u8], tracks: &[CatalogTrack], trucks: &[CatalogTruck]) -> Result<LoadedRace, String> {
    let game = parse_mtm2_saved_game(bytes)?;
    let sit = parse_mtm_sit_text(&game.sit, "", WORLD_FT);
    let named = saved_track(&game, sit.track_name.as_deref(), &sit.lvl_name, sit.track_type_code, sit.track_length, tracks);
    let Some(named) = named else { return Err("The saved race's track is not installed.".into()) };
    let file_of = |name: &str| listed_truck(trucks, &bare(name)).map(|t| t.file.as_str());
    let Some(player) = file_of(&game.player_truck) else {
        return Err("The saved race's truck is not installed.".into());
    };
    let vehicles: Vec<_> = sit.trucks.iter().filter(|t| t.player_slot != Some(true)).collect();
    // The race's entrants: the player, then each other truck once (game/race-setup.js `raceDrivers`).
    let mut order: Vec<usize> = Vec::new();
    let mut used: HashSet<usize> = HashSet::new();
    let mut take = |file: &str, order: &mut Vec<usize>| {
        let file = bare(file);
        if let Some(i) = game.trucks.iter().enumerate().position(|(k, t)| !used.contains(&k) && bare(&t.file) == file) {
            used.insert(i);
            order.push(i);
        }
    };
    take(&game.player_truck, &mut order);
    let mut opponents: Vec<String> = Vec::new();
    for t in &game.trucks {
        let Some(file) = file_of(&t.file) else { continue };
        if file == player || opponents.iter().any(|o| o == file) || opponents.len() >= 7 {
            continue;
        }
        opponents.push(file.to_string());
        take(&t.file, &mut order);
    }
    let mine = order.first().and_then(|&k| game.trucks.get(k));
    let race_times = sit.race_times;
    let mut saved_trucks = Vec::new();
    for &k in &order {
        let Some((v, s)) = vehicles.get(k).and_then(|v| v.state.as_ref().map(|s| (v, s))) else { break };
        let laps = count(s.laps);
        saved_trucks.push(SavedTruckState {
            pos: v.position_ft.unwrap_or(v.position),
            bvel: s.bvel,
            euler: [v.theta, v.phi, v.psi],
            rates: s.rates,
            gear: if s.gear.is_finite() { s.gear.trunc() as i32 } else { 0 },
            autopilot: s.autopilot != 0.0 && !s.autopilot.is_nan(),
            cnumber: count(s.cnumber) as usize,
            progress: s.segments,
            laps,
            pass_count: count(s.staged),
            finished: s.finished != 0.0 && !s.finished.is_nan(),
            checkpoint: count(s.next_checkpoint) as usize,
            race_time: s.total_race_time,
            fastest_lap: s.fastest_lap,
            lap_times: s.lap_times.iter().take((laps as usize).max(1)).copied().collect(),
            splits: s.checkpoint_times.get(laps as usize).cloned().unwrap_or_default(),
        });
    }
    let saved = SavedRaceState {
        clock: race_times.map_or(f64::NAN, |r| r[0]),
        start_time: race_times.map_or(f64::NAN, |r| r[1]),
        trucks: saved_trucks,
        cpx: game.cpx_state.as_ref().map(|state| {
            order.iter().map(|&k| state.get(k).map_or((0.0, 0), |c| (c.penalty_ms, c.course as i64))).collect()
        }),
    };
    Ok(LoadedRace {
        track: named.clone(),
        truck: player.to_string(),
        opponents,
        laps: count(game.laps),
        weather: count(game.weather),
        setup: mine.map(|m| Garage {
            suspension: count(m.suspension) as u8,
            transfer_setting: m.transfer as i32,
            tire_cut: count(m.tire_cut) as u8,
            evo: DEFAULT_EVO_GARAGE,
            cpr: None,
        }),
        saved,
        damage: order
            .iter()
            .map(|&k| vehicles.get(k).and_then(|v| v.state.as_ref()).and_then(|s| s.damage_code).unwrap_or(0.0) as u32)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openphotex::mtm::write::sit_truck_lines;

    const DELIMITER: &str = "*********************************************";

    /// The level SIT the JS test makes with `writeMtm2Sit`, the same lines.
    fn level_sit() -> String {
        let head = "TPARK.LVL\n!Race Track Name\nFarm Road 29\nRace Track Locale\nBubba's Backyard\nTrack Longtitude, Latitude\n\
            7947984,7947988\nTrack Logo .BMP file\nUI\\A.BMP\nTrack Map .BMP file\nUI\\B.BMP\nTrack Fly-By .AVI file\nSonic\n\
            Track Announcer .WAV file\nTrack\nTrack Description .TXT file\nTPARK.TXT\nTrack Race Type\n0\n@Redbook Audio Track\n2\n\
            !ambient sound,track length,weather mask\n0,0.00,0\nviewmode,spotd,spotp,spoth,zoom\n0,16384,-16383,24832,98304\n\
            $racetime, raceStartTime, dragDebugTimer\n0,0,0\ncontrolflag, autoShift, autoStage, bothStaged, bothStagedPrev\n0,1,0,0,0\n\
            stageComFlag, bonusLapFlag\n0,0";
        let tail = "*** Ramps ***\n0\n*** Boxes ***\n0\n*** Cylinders ***\n0\n*** Top Crush ***\n0\n*** Course ***\n\
            c1Count,course_direction\n1,0\n********************************************* 1\nctype,cspeed_type\n1,0\ncstart\n\
            0.00,0.00,0.00\ncend\n100.00,0.00,0.00\ncdec_point,cspeed,lastentry\n30,0,0\n&cSpeedLimit,cTrackWidth\n0.00,0.00\n\
            @*********** Extended Course Definitions *************\n4\n[Course 1] c1Count,course_direction\n0,0\n\
            [Course 2] c1Count,course_direction\n0,0\n[Course 3] c1Count,course_direction\n0,0\n[Course 4] c1Count,course_direction\n\
            0,0\n*** Stadium ***\nstadiumFlag,stadiumModelName\n0,none\n*** Backdrop ***\nbackdropType,backdropCount\n0,0\n\
            backdropModelName\n";
        let slot = |x: f64| Mtm2SitTruck {
            truck_file: None,
            position: sit_triple([x, 0.0, if x == 0.0 { 0.0 } else { 100.0 }]),
            orient: sit_triple([0.0; 3]),
            course_to_follow: None,
            state: None,
        };
        let mut lines: Vec<String> = head.lines().map(String::from).collect();
        lines.extend(["*** Your Truck (Not used anymore) ***".to_string(), DELIMITER.into()]);
        lines.extend(sit_truck_lines(&slot(0.0)));
        lines.extend(["*** Vehicles ***".to_string(), "3".into()]);
        for i in 0..3 {
            lines.push(DELIMITER.into());
            lines.extend(sit_truck_lines(&slot(100.0 + i as f64)));
        }
        lines.extend(tail.lines().map(String::from));
        lines.extend([String::new(), String::new()]);
        lines.join("\r\n")
    }

    fn track(path: &str, file: &str, name: &str, game: &str, level: &str) -> CatalogTrack {
        CatalogTrack {
            path: path.into(),
            file: file.into(),
            name: name.into(),
            game: game.into(),
            level: level.into(),
            ..Default::default()
        }
    }

    fn tracks() -> Vec<CatalogTrack> {
        vec![
            track("WORLD\\ALPINE.SIT", "ALPINE.SIT", "Alpine", "MTM2", "ALPINE.LVL"),
            track("WORLD\\WAR.SIT", "WAR.SIT", "Torture Pit", "MTM2", "SNAKE.LVL"),
            track("WORLD\\EVO.SIT", "EVO.SIT", "Somewhere", "MTM1", "EVO.LVL"),
            track("WORLD\\TPARK.SIT", "TPARK.SIT", "Farm Road 29", "MTM2", "TPARK.LVL"),
        ]
    }

    fn trucks() -> Vec<CatalogTruck> {
        ["BIGFOOT.TRK", "GRAVEDIG.TRK", "SNAKEBIT.TRK"].iter().map(|f| CatalogTruck { file: f.to_string(), ..Default::default() }).collect()
    }

    fn saved() -> SavedRaceState {
        SavedRaceState {
            clock: 47.25,
            start_time: 3.0,
            trucks: (0..3)
                .map(|i| SavedTruckState {
                    pos: [500.0 + i as f64, 20.0, 600.0],
                    bvel: [0.0, 0.0, 40.0 + i as f64],
                    euler: [0.0, 0.0, 1.0 + i as f64],
                    rates: [0.0, 0.1, 0.0],
                    gear: 5,
                    autopilot: i != 0,
                    cnumber: 4,
                    progress: 12.0,
                    laps: 1,
                    pass_count: 7,
                    finished: false,
                    checkpoint: 2,
                    race_time: 40.0,
                    fastest_lap: 40.0,
                    lap_times: vec![40.0],
                    splits: vec![10.0, 11.0],
                })
                .collect(),
            cpx: None,
        }
    }

    fn entrants() -> Vec<Entrant> {
        ["BIGFOOT.TRK", "GRAVEDIG.TRK", "SNAKEBIT.TRK"]
            .iter()
            .enumerate()
            .map(|(i, f)| Entrant { name: String::new(), file: f.to_string(), player: i == 0, slot: i })
            .collect()
    }

    #[test]
    fn the_race_index_is_its_place_among_the_mtm2_tracks_torture_pit_left_out() {
        let tracks = tracks();
        assert_eq!(race_index_of(&tracks[3], &tracks), 1);
        assert_eq!(race_index_of(&tracks[2], &tracks), 0, "another game's track");
    }

    #[test]
    fn a_race_saved_as_mtm2s_saved_game_reads_back_as_the_same_race_the_player_first() {
        let (tracks, trucks, saved, entrants, sit) = (tracks(), trucks(), saved(), entrants(), level_sit());
        let setup = Garage { suspension: 0, transfer_setting: 1800, tire_cut: 2, evo: DEFAULT_EVO_GARAGE, cpr: None };
        let bytes = saved_game_bytes(&SaveRace {
            track: &tracks[3],
            tracks: &tracks,
            laps: 3,
            weather: 2,
            entrants: &entrants,
            setup: Some(&setup),
            saved: &saved,
            damage: &[0, 0x4000_0000, 0],
            sit_text: &sit,
        })
        .unwrap();
        let head = parse_mtm2_saved_game(&bytes).unwrap();
        assert_eq!(head.player_truck, "BIGFOOT.TRK");
        assert_eq!(head.race_index, 1.0);
        assert_eq!(head.trucks[0], Mtm2SavedTruck { file: "BIGFOOT.TRK".into(), tire_cut: 2.0, suspension: 0.0, transfer: 1800.0 });

        let race = read_saved_game(&bytes, &tracks, &trucks).unwrap();
        assert_eq!(race.track, tracks[3]);
        assert_eq!(race.truck, "BIGFOOT.TRK");
        assert_eq!(race.opponents, ["GRAVEDIG.TRK", "SNAKEBIT.TRK"]);
        assert_eq!(race.laps, 3);
        assert_eq!(race.weather, 2);
        assert_eq!(race.setup, Some(setup));
        assert_eq!(race.damage, [0, 0x4000_0000, 0]);
        assert_eq!(race.saved.clock, 47.25);
        assert_eq!(race.saved.start_time, 3.0);
        assert_eq!(race.saved.cpx, None);
        let t = &race.saved.trucks[2];
        assert_eq!(t.pos, [502.0, 20.0, 600.0]);
        assert_eq!(t.bvel, [0.0, 0.0, 42.0]);
        assert_eq!(t.euler, [0.0, 0.0, 3.0]);
        assert_eq!(t.laps, 1);
        assert_eq!(t.checkpoint, 2);
        assert_eq!(t.lap_times, [40.0]);
        assert_eq!(&t.splits[..2], [10.0, 11.0]);
        // The rest of the state, which the JS test leaves out.
        assert_eq!((t.gear, t.autopilot, t.cnumber, t.pass_count, t.finished), (5, true, 4, 7, false));
        assert!(!race.saved.trucks[0].autopilot);
    }

    #[test]
    fn a_file_that_is_not_a_saved_game_or_names_a_track_not_installed_is_refused_with_a_reason() {
        let (tracks, trucks, saved, entrants, sit) = (tracks(), trucks(), saved(), entrants(), level_sit());
        let err = read_saved_game(b"hello\r\n", &tracks, &trucks).unwrap_err();
        assert!(err.contains("Invalid saved game"), "{err}");
        let bytes = saved_game_bytes(&SaveRace {
            track: &tracks[3],
            tracks: &tracks,
            laps: 3,
            weather: 0,
            entrants: &entrants,
            setup: None,
            saved: &saved,
            damage: &[],
            sit_text: &sit,
        })
        .unwrap();
        let err = read_saved_game(&bytes, &tracks[..3], &trucks).unwrap_err();
        assert!(err.contains("track is not installed"), "{err}");
    }

    #[test]
    fn another_games_track_loads_as_itself_and_one_not_installed_never_as_another() {
        let (trucks, saved, entrants) = (trucks(), saved(), entrants());
        let others = [
            track("WORLD\\CIRC1.SIT", "CIRC1.SIT", "Arizona", "MTM1", "DEMO.LVL"),
            track("WORLD\\CALI.SIT", "CALI.SIT", "California Speedway", "CPR", "CALI.LVL"),
            track("WORLD\\CASTLE.SIT", "CASTLE.SIT", "Castle Rock", "EVO2", "CASTLE.LVL"),
            // Two races on one level, and a second track of a stock one's name.
            track("WORLD\\CITY1.SIT", "CITY1.SIT", "City: North", "MTM2", "CITY.LVL"),
            track("WORLD\\CITY2.SIT", "CITY2.SIT", "City: South", "MTM2", "CITY.LVL"),
            track("WORLD\\TPARK.SI2", "TPARK.SI2", "Farm Road 29", "MTM2", "TPARK.LVL"),
        ];
        // Farm Road 29 first, as in the game's own list: what every one of these was once started as.
        let mut all = tracks();
        all.rotate_right(1);
        all.extend(others.clone());
        let save = |t: &CatalogTrack, name: &str| {
            let sit = level_sit().replacen("TPARK.LVL", &t.level, 1).replacen("Farm Road 29", name, 1);
            saved_game_bytes(&SaveRace { track: t, tracks: &all, laps: 3, weather: 0, entrants: &entrants, setup: None, saved: &saved, damage: &[], sit_text: &sit }).unwrap()
        };
        for t in std::iter::once(&all[0]).chain(&others) {
            let bytes = save(t, &t.name);
            assert_eq!(read_saved_game(&bytes, &all, &trucks).unwrap().track, *t);
            if t.level != "TPARK.LVL" {
                let without: Vec<CatalogTrack> = all.iter().filter(|x| x.level != t.level).cloned().collect();
                assert!(read_saved_game(&bytes, &without, &trucks).unwrap_err().contains("track is not installed"), "{}", t.file);
            }
        }
        assert!(read_saved_game(&save(&others[4], "City: East"), &all, &trucks).is_err(), "a race on a level two others share");
    }
}
