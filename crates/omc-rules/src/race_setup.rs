//! Who races and where they start, ported from OpenMTM2 `src/game/race-setup.js` (MONSTER_EXE_ANALYSIS.md section
//! 9, "Who races" and "The grid"): the player is driver 0, a computer driver is added for each flagged catalogue truck
//! other than the player's (in catalogue order), and the first start slots are shuffled among the drivers. Also the
//! time and place formats the menus print. The Summit board and the Rumble grid are the race's;
//! the party modes' filled grid is `fill_grid`.

use crate::catalog::CatalogTruck;

/// The default computer driver names (0x551f90).
pub const CPU_NAMES: [&str; 8] = ["Mark", "Greg", "Rich", "Brett", "Gaither", "Chuck", "Terry", "Joe"];
/// The longest name Options lets a computer driver have.
pub const CPU_NAME_MAX: usize = 16;
/// The built-in `defaultOpponents` (MONSTER.INI).
pub const DEFAULT_OPPONENTS: usize = 3;
/// The rows a board of every driver has: a field larger than the game's shows its first, the player's own the last of
/// them when it is farther down (`BOARD_ROWS`).
const BOARD_ROWS: usize = 12;

/// Whether row `k` of a board is shown, `mine` the player's own place on it (`summitBoard`).
pub fn on_board(k: usize, mine: Option<usize>) -> bool {
    mine == Some(k) || k < BOARD_ROWS - usize::from(mine.is_some_and(|m| m >= BOARD_ROWS))
}

/// The grid places a player may pick (Start position) on a grid of `most`: 0 the shuffle, then 1 to it (`startPlaces`).
pub fn start_places(most: usize) -> Vec<u32> {
    (0..=most as u32).collect()
}

/// The `i`th computer driver's name: past the last of `names` they come round again, numbered.
fn driver_name(names: &[String], i: usize) -> String {
    let n = names.len().max(1);
    let name = names.get(i % n).cloned().unwrap_or_else(|| CPU_NAMES[i % CPU_NAMES.len()].to_string());
    if i < n { name } else { format!("{name} {}", i / n + 1) }
}

/// `cpuNames`: the player's own names (Options, Advanced) where they are names, else the game's.
pub fn cpu_names(custom: &[Option<String>]) -> Vec<String> {
    CPU_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let own: String = custom.get(i).cloned().flatten().map(|s| s.trim().chars().take(CPU_NAME_MAX).collect()).unwrap_or_default();
            if own.is_empty() {
                name.to_string()
            } else {
                own
            }
        })
        .collect()
}

/// A driver of the race.
#[derive(Debug, Clone, PartialEq)]
pub struct Entrant {
    pub name: String,
    pub file: String,
    pub player: bool,
    /// The start-grid slot (`seatDrivers`).
    pub slot: usize,
}

/// The opponents: the Races screen's exact list, or the game's default draw of a number.
#[derive(Debug, Clone, PartialEq)]
pub enum Opponents {
    Count(usize),
    Files(Vec<String>),
}

pub struct DriversInput<'a> {
    pub player_truck: &'a str,
    pub trucks: &'a [CatalogTruck],
    pub slots: usize,
    pub opponents: Opponents,
    pub player_name: &'a str,
    pub spectator: bool,
    pub names: &'a [String],
}

/// `raceDrivers`: who races, the player first, before they are seated. With more `slots` than the game's eight (an
/// extension's), a truck picked more than once races more than once.
pub fn race_drivers(input: &DriversInput, random: &mut dyn FnMut() -> f64) -> Vec<Entrant> {
    let mut catalogue: Vec<&CatalogTruck> = input.trucks.iter().filter(|t| !t.hidden).collect();
    let names = input.names;
    // Watching, the last name is taken by the first truck: the next one round skips it.
    let name = |i: usize| driver_name(names, if input.spectator && i + 1 >= names.len() { i + 1 } else { i });
    let first = if input.spectator {
        Entrant { name: driver_name(names, names.len().max(1) - 1), file: input.player_truck.into(), player: false, slot: 0 }
    } else {
        Entrant { name: input.player_name.into(), file: input.player_truck.into(), player: true, slot: 0 }
    };
    let mut drivers = vec![first];
    let cap = input.slots;
    match &input.opponents {
        Opponents::Files(files) => {
            let mut selected: Vec<String> = Vec::new();
            for f in files {
                let u = f.to_uppercase();
                if cap > 8 || !selected.contains(&u) {
                    selected.push(u);
                }
            }
            for file in selected {
                if let Some(t) = catalogue.iter().find(|t| t.file.to_uppercase() == file) {
                    if (input.spectator || t.file != input.player_truck) && drivers.len() < cap {
                        drivers.push(Entrant { name: name(drivers.len() - 1), file: t.file.clone(), player: false, slot: 0 });
                    }
                }
            }
        }
        Opponents::Count(n) => {
            // Only MTM's own trucks are drawn: another game's vehicle races when the player picks it.
            let own: Vec<&CatalogTruck> = catalogue.iter().copied().filter(|t| t.is_mtm()).collect();
            if !own.is_empty() {
                catalogue = own;
            }
            let mut flagged: Vec<usize> = Vec::new();
            let mut tries = n * 5;
            while tries > 0 && flagged.len() < *n && !catalogue.is_empty() {
                let k = ((random() * catalogue.len() as f64).floor() as usize).min(catalogue.len() - 1);
                if !flagged.contains(&k) {
                    flagged.push(k);
                }
                tries -= 1;
            }
            for (i, t) in catalogue.iter().enumerate() {
                if flagged.contains(&i) && t.file != input.player_truck && drivers.len() < cap {
                    drivers.push(Entrant { name: name(drivers.len() - 1), file: t.file.clone(), player: false, slot: 0 });
                }
            }
        }
    }
    drivers
}

/// `seatDrivers`: as many as the grid holds, the start slots shuffled among them; `place` (Start position) puts the
/// player on that grid place, 0 leaves it to the shuffle.
pub fn seat_drivers(drivers: Vec<Entrant>, slots: usize, random: &mut dyn FnMut() -> f64, place: u32) -> Vec<Entrant> {
    let mut seated: Vec<Entrant> = drivers.into_iter().take(slots).collect();
    let mut order: Vec<usize> = (0..seated.len()).collect();
    for i in (1..order.len()).rev() {
        let j = ((random() * (i + 1) as f64).floor() as usize).min(i);
        order.swap(i, j);
    }
    if let Some(me) = seated.iter().position(|d| d.player) {
        if place > 0 {
            let want = (place as usize).min(seated.len()) - 1;
            if let Some(holder) = order.iter().position(|&s| s == want) {
                order.swap(me, holder);
            }
        }
    }
    for (d, s) in seated.iter_mut().zip(order) {
        d.slot = s;
    }
    seated
}

/// `raceEntrants`: `race_drivers` then `seat_drivers`.
pub fn race_entrants(input: &DriversInput, random: &mut dyn FnMut() -> f64, place: u32) -> Vec<Entrant> {
    let d = race_drivers(input, random);
    seat_drivers(d, input.slots, random, place)
}

/// A race time as the HUD prints it, `%02d:%05.2f` (minutes, seconds).
pub fn format_race_time(seconds: f64) -> String {
    let s = seconds.max(0.0);
    let minutes = (s / 60.0).trunc();
    format!("{:02}:{:05.2}", minutes as i64, s - minutes * 60.0)
}

/// "1st", "2nd", ... as the standings list prints places.
pub fn ordinal(place: u32) -> String {
    match place {
        1 => "1st".into(),
        2 => "2nd".into(),
        3 => "3rd".into(),
        11..=13 | 111..=113 => format!("{place}th"),
        _ => format!("{place}{}", ["th", "st", "nd", "rd"].get(place as usize % 10).unwrap_or(&"th")),
    }
}

/// A start slot: where a truck stands and its heading (`grid[i]`); `filled` for one `fill_grid` added.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridSlot {
    pub pos: [f64; 3],
    pub heading: f64,
    pub filled: bool,
}

/// The party grid's spacing: across, back, and the least distance between two slots, feet (`PARTY_GRID_*`).
pub const PARTY_GRID_ACROSS_FT: f64 = 30.0;
pub const PARTY_GRID_BACK_FT: f64 = 40.0;
pub const PARTY_GRID_CLEAR_FT: f64 = 20.0;
/// How high over the ground a filled slot is held when the first gives no height to copy, feet.
const PARTY_RIDE_FT: f64 = 6.0;

/// A party mode's grid on a track with fewer start slots than trucks (`fillGrid`): behind and beside the first slot,
/// or the start, in pairs 30 ft apart, a row every 40 ft, facing its way, riding as high over the ground as the first
/// slot, none within 20 ft of another. `height_at(x, z, ref_y)` is the ground a truck is set down on
/// (game/spawn-ground.js), or none.
pub fn fill_grid(grid: &[GridSlot], count: usize, height_at: Option<&dyn Fn(f64, f64, f64) -> f64>, start: Option<GridSlot>) -> Vec<GridSlot> {
    if grid.len() >= count {
        return grid.to_vec();
    }
    let Some(first) = grid.first().copied().or(start.map(|s| GridSlot { filled: false, ..s })) else { return grid.to_vec() };
    let mut out = if grid.is_empty() { vec![first] } else { grid.to_vec() };
    let h = first.heading;
    let (fwd, right) = ([h.sin(), h.cos()], [h.cos(), -h.sin()]);
    let ground = |x: f64, z: f64| height_at.map(|f| f(x, z, first.pos[1]));
    let base = ground(first.pos[0], first.pos[2]).filter(|b| b.is_finite());
    let ride = base.map(|b| (first.pos[1] - b).clamp(2.0, 20.0));
    for row in 0..16 {
        if out.len() >= count {
            break;
        }
        for across in [0.0, 1.0, -1.0, 2.0, -2.0] {
            if out.len() >= count {
                break;
            }
            let row = row as f64;
            let x = first.pos[0] - fwd[0] * row * PARTY_GRID_BACK_FT + right[0] * across * PARTY_GRID_ACROSS_FT;
            let z = first.pos[2] - fwd[1] * row * PARTY_GRID_BACK_FT + right[1] * across * PARTY_GRID_ACROSS_FT;
            if !out.iter().all(|s| (s.pos[0] - x).hypot(s.pos[2] - z) >= PARTY_GRID_CLEAR_FT) {
                continue;
            }
            let g = ground(x, z).filter(|g| g.is_finite());
            let y = match (ride, g) {
                (Some(r), Some(g)) => g + r,
                (None, Some(g)) => g + PARTY_RIDE_FT,
                _ => first.pos[1],
            };
            out.push(GridSlot { pos: [x, y, z], heading: h, filled: true });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/race-setup.test.mjs.
    use super::*;

    fn trucks() -> Vec<CatalogTruck> {
        ["A", "B", "C", "D", "E", "F", "G", "H", "I"].iter().map(|f| CatalogTruck { file: format!("{f}.TRK"), ..Default::default() }).collect()
    }

    fn seeded(seed: u32) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            s as f64 / 4294967296.0
        }
    }

    fn names() -> Vec<String> {
        cpu_names(&[])
    }

    #[test]
    fn the_player_then_flagged_trucks_in_catalogue_order() {
        let mut t = trucks();
        t.push(CatalogTruck { file: "CHUCK.TRK".into(), hidden: true, ..Default::default() });
        let n = names();
        let input = DriversInput { player_truck: "I.TRK", trucks: &t, slots: 8, opponents: Opponents::Count(7), player_name: "You", spectator: false, names: &n };
        let e = race_entrants(&input, &mut seeded(1), 0);
        assert_eq!(e.len(), 8);
        assert_eq!((e[0].name.as_str(), e[0].file.as_str(), e[0].player), ("You", "I.TRK", true));
        assert_eq!(e[1..].iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), CPU_NAMES[..7]);
        let files: Vec<_> = e[1..].iter().map(|x| x.file.clone()).collect();
        let mut sorted = files.clone();
        sorted.sort();
        assert_eq!(files, sorted);
        assert!(!files.contains(&"CHUCK.TRK".to_string()));
    }

    #[test]
    fn drawing_the_players_truck_leaves_one_fewer() {
        let t = trucks();
        let n = names();
        let draws = [0.0, 0.15, 0.3];
        let mut k = 0;
        let mut r = move || {
            let v = draws.get(k).copied().unwrap_or(0.0);
            k += 1;
            v
        };
        let input = DriversInput { player_truck: "A.TRK", trucks: &t, slots: 8, opponents: Opponents::Count(DEFAULT_OPPONENTS), player_name: "You", spectator: false, names: &n };
        let e = race_entrants(&input, &mut r, 0);
        assert_eq!(e.iter().map(|x| x.file.as_str()).collect::<Vec<_>>(), ["A.TRK", "B.TRK", "C.TRK"]);
    }

    #[test]
    fn the_dialogs_trucks_are_the_exact_field() {
        let t = trucks();
        let n = names();
        let files = ["D.TRK", "B.TRK", "D.TRK", "A.TRK", "missing.trk"].map(String::from).to_vec();
        let input = DriversInput { player_truck: "A.TRK", trucks: &t, slots: 8, opponents: Opponents::Files(files), player_name: "You", spectator: false, names: &n };
        let e = race_entrants(&input, &mut seeded(2), 0);
        assert_eq!(e.iter().map(|x| x.file.as_str()).collect::<Vec<_>>(), ["A.TRK", "D.TRK", "B.TRK"]);
        assert_eq!(e[1..].iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Mark", "Greg"]);
    }

    #[test]
    fn every_driver_gets_a_different_slot() {
        let t = trucks();
        let n = names();
        for seed in 1..20 {
            let input = DriversInput { player_truck: "A.TRK", trucks: &t, slots: 8, opponents: Opponents::Count(5), player_name: "You", spectator: false, names: &n };
            let e = race_entrants(&input, &mut seeded(seed), 0);
            let mut s: Vec<_> = e.iter().map(|x| x.slot).collect();
            s.sort();
            assert_eq!(s, (0..e.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn the_start_place_puts_the_player_there() {
        let t = trucks();
        let n = names();
        let input = DriversInput { player_truck: "A.TRK", trucks: &t, slots: 8, opponents: Opponents::Count(5), player_name: "You", spectator: false, names: &n };
        let e = race_entrants(&input, &mut seeded(3), 1);
        assert_eq!(e[0].slot, 0);
    }

    #[test]
    fn times_and_places() {
        assert_eq!(format_race_time(0.0), "00:00.00");
        assert_eq!(format_race_time(65.256), "01:05.26");
        assert_eq!(format_race_time(600.5), "10:00.50");
        assert_eq!(ordinal(1), "1st");
        assert_eq!(ordinal(8), "8th");
        assert_eq!([12, 20, 21, 32].map(ordinal), ["12th", "20th", "21st", "32nd"]);
    }

    // tests/race-setup.test.mjs "a field larger than the game's"
    #[test]
    fn a_field_larger_than_the_games() {
        let t = trucks();
        let n = names();
        let files: Vec<String> = (0..40).map(|i| t[1 + i % 8].file.clone()).collect();
        let mut input = DriversInput { player_truck: "A.TRK", trucks: &t, slots: 32, opponents: Opponents::Files(files), player_name: "You", spectator: false, names: &n };
        let e = race_entrants(&input, &mut seeded(4), 20);
        assert_eq!((e.len(), e[0].slot, e[8].name.as_str(), e[9].name.as_str(), e[17].name.as_str()), (32, 19, "Joe", "Mark 2", "Mark 3"));
        input.spectator = true;
        let e = race_entrants(&input, &mut seeded(4), 0);
        let mut names: Vec<_> = e.iter().map(|x| x.name.clone()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 32);
        input.slots = 8;
        assert_eq!(race_entrants(&input, &mut seeded(4), 0).len(), 8);
        // The board: the player's row stays on it.
        assert_eq!((0..32).filter(|&k| on_board(k, Some(20))).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 20]);
        assert_eq!((0..32).filter(|&k| on_board(k, None)).count(), 12);
    }

    #[test]
    fn computer_names() {
        assert_eq!(cpu_names(&[]), CPU_NAMES.map(String::from).to_vec());
        let names = cpu_names(&[Some("  Zed ".into()), Some(String::new()), None, Some("x".repeat(40))]);
        assert_eq!(names[..4], ["Zed".to_string(), "Greg".into(), "Rich".into(), "x".repeat(CPU_NAME_MAX)]);
    }
    // tests/party-modes.test.mjs "a party mode on a track with too few start slots gets a grid round the first"
    #[test]
    fn a_party_grid_round_the_first_slot() {
        let first = GridSlot { pos: [100.0, 16.0, 100.0], heading: 0.0, filled: false };
        let ground = |_: f64, _: f64, _: f64| 10.0;
        let grid = fill_grid(&[first], 6, Some(&ground), None);
        assert_eq!(grid.len(), 6);
        assert!(grid.iter().all(|s| s.pos[1] == 16.0 && s.heading == 0.0));
        for i in 0..grid.len() {
            for j in i + 1..grid.len() {
                assert!((grid[i].pos[0] - grid[j].pos[0]).hypot(grid[i].pos[2] - grid[j].pos[2]) >= 20.0);
            }
        }
        assert!(grid[1..].iter().all(|s| s.pos[2] <= 100.0));
        assert_eq!(fill_grid(&[], 4, Some(&ground), Some(GridSlot { pos: [0.0, 16.0, 0.0], heading: 0.0, filled: false })).len(), 4);
        let full = [GridSlot { pos: [0.0; 3], heading: 0.0, filled: false }, GridSlot { pos: [50.0, 0.0, 0.0], heading: 0.0, filled: false }];
        assert_eq!(fill_grid(&full, 2, None, None), full.to_vec());
    }
}
