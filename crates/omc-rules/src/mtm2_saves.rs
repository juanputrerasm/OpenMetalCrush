//! The game's own drivers and Hall of Fame files to the port's, and back, ported from OpenMTM2 `src/game/mtm2-saves.js`
//! (MONSTER_EXE_ANALYSIS.md 16; the formats are OpenPhotex's `player_pro` and `high_scores`). `player.pro`'s last four
//! numbers are read as the Garage setup, tire cut, suspension and transfer (the analysis marks that a hypothesis).

use crate::catalog::{Catalog, CatalogTrack, CatalogTruck};
use crate::hall_of_fame::{add_entry, Hall, HallEntry};
use crate::profile::{clean_garage, clean_name, new_driver, Driver, Profiles};
use openphotex::mtm::high_scores::{MtmHighScore, MtmHighScoreTrack};
use crate::truck_files::{listed_truck, truck_stem};
use openphotex::mtm::player_pro::{new_mtm_driver, MtmDriver, MtmPlayerPro};
use serde_json::json;

fn key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// `findTruck`: by its file (with or without the extension; the listed one of a `.TRK` and `.TR2` pair) or its name.
pub fn find_truck<'a>(trucks: &'a [CatalogTruck], text: &str) -> Option<&'a CatalogTruck> {
    let k = key(text);
    if k.is_empty() {
        return None;
    }
    listed_truck(trucks, &k).or_else(|| trucks.iter().find(|t| key(truck_stem(&t.file)) == truck_stem(&k) || key(&t.name) == k))
}

/// `findTrack`: by its name or its file.
pub fn find_track<'a>(tracks: &'a [CatalogTrack], text: &str) -> Option<&'a CatalogTrack> {
    tracks.iter().find(|t| key(&t.name) == key(text) || key(&t.file) == key(text))
}

/// `driversFromPlayerPro`.
pub fn drivers_from_player_pro(pro: &MtmPlayerPro, trucks: &[CatalogTruck]) -> Vec<Driver> {
    pro.drivers
        .iter()
        .filter(|d| !clean_name(&d.name).is_empty())
        .map(|d| {
            let mut driver = new_driver(&d.name);
            let [tire_cut, suspension, transfer, _] = d.settings;
            driver.garage = clean_garage(Some(&json!({ "suspension": suspension, "tireCut": tire_cut, "transferSetting": transfer })));
            driver.last_truck = find_truck(trucks, &d.truck).map(|t| t.file.clone());
            driver
        })
        .collect()
}

/// `mergeDrivers`: a name the profiles have already keeps the port's driver. `(added, kept)`.
pub fn merge_drivers(profiles: &mut Profiles, drivers: Vec<Driver>) -> (Vec<String>, Vec<String>) {
    let (mut added, mut kept) = (Vec::new(), Vec::new());
    for d in drivers {
        if profiles.drivers.iter().any(|p| key(&p.name) == key(&d.name)) {
            kept.push(d.name);
            continue;
        }
        added.push(d.name.clone());
        profiles.drivers.push(d);
    }
    (added, kept)
}

/// `isoDate`: `MM/DD/YY` as `YYYY-MM-DD` (years from 90 in the 1900s); `today` when it does not read.
pub fn iso_date(date: &str, today: &str) -> String {
    let parts: Vec<&str> = date.trim().split('/').collect();
    let ok = parts.len() == 3 && parts[0].len() <= 2 && parts[1].len() <= 2 && (2..=4).contains(&parts[2].len()) && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !ok {
        return today.to_string();
    }
    let mut year: u32 = parts[2].parse().unwrap_or(0);
    if year < 100 {
        year += if year >= 90 { 1900 } else { 2000 };
    }
    format!("{year}-{:0>2}-{:0>2}", parts[0], parts[1])
}

/// `gameDate`: `YYYY-MM-DD` as the game's `MM/DD/YY`.
pub fn game_date(iso: &str) -> String {
    let b = iso.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r.clone()).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if b.len() >= 10 && digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10) {
        format!("{}/{}/{}", &iso[5..7], &iso[8..10], &iso[2..4])
    } else {
        "01/01/98".into()
    }
}

/// `mergeHighScores`: the game's boards added entry by entry. `(added, skipped tracks)`.
pub fn merge_high_scores(hall: &mut Hall, boards: &[MtmHighScoreTrack], catalog: &Catalog, today: &str) -> (usize, Vec<String>) {
    let mut added = 0;
    let mut skipped: Vec<String> = Vec::new();
    for board in boards {
        let Some(track) = find_track(&catalog.tracks, &board.track) else {
            if !skipped.contains(&board.track) {
                skipped.push(board.track.clone());
            }
            continue;
        };
        for e in &board.entries {
            let mode = if e.summit || track.race_type == "summit" {
                "summit"
            } else if track.race_type == "rally" {
                "rally"
            } else {
                "circuit"
            };
            let name = clean_name(&e.driver);
            let entry = HallEntry {
                name: if name.is_empty() { "?".into() } else { name },
                truck: find_truck(&catalog.trucks, &e.truck).map(|t| t.file.clone()).unwrap_or_else(|| e.truck.clone()),
                track: track.key().to_string(),
                track_name: track.name.clone(),
                mode: mode.into(),
                difficulty: e.skill.clamp(0.0, 2.0) as i32,
                laps: if mode == "summit" { (e.time / 60.0).round() as i32 } else { 0 },
                points: e.points,
                time: e.time,
                fastest_lap: 0.0,
                date: iso_date(&e.date, today),
                replay: None,
            };
            let same = hall.entries.iter().any(|h| h.track == entry.track && h.mode == entry.mode && h.name == entry.name && h.time == entry.time && h.points == entry.points);
            if !same && add_entry(hall, entry).is_some() {
                added += 1;
            }
        }
    }
    (added, skipped)
}

/// `highScoresFromHall`: the port's Hall of Fame as the game's boards, by track name; tournaments left out.
pub fn high_scores_from_hall(hall: &Hall, catalog: &Catalog) -> Vec<MtmHighScoreTrack> {
    let mut boards: Vec<MtmHighScoreTrack> = Vec::new();
    for e in hall.entries.iter().filter(|e| e.mode != "tournament") {
        let name = catalog.track(&e.track).or_else(|| find_track(&catalog.tracks, &e.track)).map(|t| t.name.clone()).unwrap_or_else(|| if e.track_name.is_empty() { e.track.clone() } else { e.track_name.clone() });
        let entry = MtmHighScore {
            date: game_date(&e.date),
            driver: e.name.clone(),
            truck: find_truck(&catalog.trucks, &e.truck).map(|t| t.name.clone()).unwrap_or_else(|| e.truck.clone()),
            time: e.time,
            points: e.points,
            skill: e.difficulty as f64,
            summit: e.mode == "summit",
        };
        match boards.iter_mut().find(|b| b.track == name) {
            Some(b) => b.entries.push(entry),
            None => boards.push(MtmHighScoreTrack { track: name, entries: vec![entry] }),
        }
    }
    boards
}

/// `playerProFromProfiles`: the port's drivers as the game's; a driver the file had (`previous`) keeps the rest.
pub fn player_pro_from_profiles(profiles: &Profiles, catalog: &Catalog, previous: Option<&MtmPlayerPro>) -> (f64, Vec<MtmDriver>) {
    let track_name = catalog.tracks.first().map(|t| t.name.clone()).unwrap_or_default();
    let drivers = profiles
        .drivers
        .iter()
        .map(|d| {
            let base = previous.and_then(|p| p.drivers.iter().find(|o| key(&o.name) == key(&d.name))).cloned().unwrap_or_else(|| new_mtm_driver(&d.name, "", &track_name));
            let truck = d.last_truck.as_deref().and_then(|t| find_truck(&catalog.trucks, t)).map(|t| t.file.clone()).unwrap_or_else(|| base.truck.clone());
            let g = &d.garage;
            MtmDriver { name: d.name.clone(), truck, settings: [g.tire_cut as f64, g.suspension as f64, g.transfer_setting as f64, base.settings[3]], ..base }
        })
        .collect();
    ((profiles.current + 1) as f64, drivers)
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/mtm2-saves.test.mjs.
    use super::*;
    use crate::hall_of_fame::{empty_hall, top_for};
    use crate::profile::empty_profiles;
    use openphotex::mtm::high_scores::{parse_mtm_high_scores, write_mtm_high_scores};
    use openphotex::mtm::player_pro::{parse_mtm_player_pro_text, write_mtm_player_pro};

    fn catalog() -> Catalog {
        Catalog {
            trucks: vec![
                CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() },
                CatalogTruck { file: "GRAVEDIG.TRK".into(), name: "Grave Digger".into(), ..Default::default() },
            ],
            tracks: vec![
                CatalogTrack { file: "WORLD\\CIRC1.SIT".into(), name: "Farm Road 29".into(), race_type: "circuit".into(), ..Default::default() },
                CatalogTrack { file: "WORLD\\SUMMIT1.SIT".into(), name: "Summit Rumble 1".into(), race_type: "summit".into(), ..Default::default() },
            ],
            problems: Vec::new(),
            set_aside: Vec::new(),
        }
    }

    #[test]
    fn drivers_come_in_with_their_garage_and_truck() {
        let a = MtmDriver { settings: [2.0, 0.0, 1700.0, 1.0], ..new_mtm_driver("Juan", "BIGFOOT.TRK", "Farm Road 29") };
        let b = MtmDriver { settings: [1.0, 1.0, 600.0, 1.0], ..new_mtm_driver("DriverX", "Grave Digger", "") };
        let pro = parse_mtm_player_pro_text(&write_mtm_player_pro(None, &[a, b])).unwrap();
        let c = catalog();
        let drivers = drivers_from_player_pro(&pro, &c.trucks);
        let d = &drivers[0];
        assert_eq!((d.name.as_str(), d.garage.tire_cut, d.garage.suspension, d.garage.transfer_setting, d.last_truck.as_deref()), ("Juan", 2, 0, 1700, Some("BIGFOOT.TRK")));
        assert_eq!(drivers[1].last_truck.as_deref(), Some("GRAVEDIG.TRK"));
        let mut profiles = empty_profiles();
        assert_eq!(merge_drivers(&mut profiles, drivers), (vec!["Juan".to_string()], vec!["DriverX".to_string()]));
        assert_eq!(profiles.drivers.len(), 2);
    }

    #[test]
    fn the_hall_goes_to_its_tracks_by_name_and_back() {
        let e = |date: &str, driver: &str, truck: &str, time: f64, points: f64, skill: f64, summit: bool| MtmHighScore { date: date.into(), driver: driver.into(), truck: truck.into(), time, points, skill, summit };
        let boards = parse_mtm_high_scores(&write_mtm_high_scores(&[
            MtmHighScoreTrack { track: "Farm Road 29".into(), entries: vec![e("04/07/98", "Juan", "Bigfoot", 95.5, 900.0, 1.0, false)] },
            MtmHighScoreTrack { track: "Summit Rumble 1".into(), entries: vec![e("10/28/26", "Ana", "Grave Digger", 300.0, 420.0, 2.0, true)] },
            MtmHighScoreTrack { track: "Not Installed".into(), entries: vec![e("01/01/98", "X", "Y", 1.0, 1.0, 0.0, false)] },
        ]))
        .unwrap();
        let c = catalog();
        let mut hall = empty_hall();
        assert_eq!(merge_high_scores(&mut hall, &boards, &c, "2026-11-27"), (2, vec!["Not Installed".to_string()]));
        let race = top_for(&hall, "WORLD\\CIRC1.SIT", "circuit")[0].clone();
        assert_eq!((race.name.as_str(), race.truck.as_str(), race.time, race.points, race.difficulty, race.date.as_str()), ("Juan", "BIGFOOT.TRK", 95.5, 900.0, 1, "1998-04-07"));
        assert_eq!(top_for(&hall, "WORLD\\SUMMIT1.SIT", "summit")[0].laps, 5);
        assert_eq!(merge_high_scores(&mut hall, &boards, &c, "2026-11-27").0, 0);
        let out = high_scores_from_hall(&hall, &c);
        let got: Vec<_> = out.iter().map(|b| (b.track.clone(), b.entries[0].truck.clone(), b.entries[0].date.clone())).collect();
        assert_eq!(got, [("Farm Road 29".to_string(), "Bigfoot".to_string(), "04/07/98".to_string()), ("Summit Rumble 1".into(), "Grave Digger".into(), "10/28/26".into())]);
        assert_eq!(iso_date("12/31/26", "x"), "2026-12-31");
        assert_eq!(game_date("1998-04-07"), "04/07/98");
    }

    #[test]
    fn drivers_written_back_keep_what_the_file_had() {
        let mut profiles = empty_profiles();
        profiles.drivers[0].garage.tire_cut = 2;
        profiles.drivers[0].garage.suspension = 0;
        profiles.drivers[0].garage.transfer_setting = 1200;
        profiles.drivers[0].last_truck = Some("BIGFOOT.TRK".into());
        let mut old = new_mtm_driver("DriverX", "x", "y");
        old.texts = ["a", "b", "c", "d", "e", "f", "g"].map(String::from).to_vec();
        let previous = MtmPlayerPro { version: 103.0, selected: 1.0, drivers: vec![old] };
        let (selected, drivers) = player_pro_from_profiles(&profiles, &catalog(), Some(&previous));
        assert_eq!((selected, drivers[0].truck.as_str(), drivers[0].settings, drivers[0].texts[0].as_str()), (1.0, "BIGFOOT.TRK", [2.0, 0.0, 1200.0, 1.0], "a"));
    }
}
