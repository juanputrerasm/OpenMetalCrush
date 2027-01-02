//! Save race and Load race between the session and the saved game, as OpenMTM2's race screen and Options hand them
//! over (`src/ui/screens/race.js` `saveRace` and `params.resume`, `src/ui/options-panel.js` `loadRace`): the
//! session's `savedRace` / `restoreRace` (omc-sim) and the saved game's state (omc-rules `saved_race`, the port of
//! `src/game/saved-race.js`), field for field.

use omc_rules::saved_race::{SavedRaceState, SavedTruckState};
use omc_sim::session::{SavedRace, SavedTruck};

pub fn from_sim(s: &SavedRace) -> SavedRaceState {
    SavedRaceState {
        clock: s.clock,
        start_time: s.start_time,
        trucks: s
            .trucks
            .iter()
            .map(|t| SavedTruckState {
                pos: t.pos,
                bvel: t.bvel,
                euler: t.euler,
                rates: t.rates,
                gear: t.gear,
                autopilot: t.autopilot,
                cnumber: t.cnumber,
                progress: t.progress,
                laps: t.laps,
                pass_count: t.pass_count,
                finished: t.finished,
                checkpoint: t.checkpoint,
                race_time: t.race_time,
                fastest_lap: t.fastest_lap,
                splits: t.splits.clone(),
                lap_times: t.lap_times.clone(),
            })
            .collect(),
        cpx: s.cpx.clone(),
    }
}

pub fn to_sim(s: &SavedRaceState) -> SavedRace {
    SavedRace {
        clock: s.clock,
        start_time: s.start_time,
        trucks: s
            .trucks
            .iter()
            .map(|t| SavedTruck {
                pos: t.pos,
                bvel: t.bvel,
                euler: t.euler,
                rates: t.rates,
                gear: t.gear,
                autopilot: t.autopilot,
                cnumber: t.cnumber,
                progress: t.progress,
                laps: t.laps,
                pass_count: t.pass_count,
                finished: t.finished,
                checkpoint: t.checkpoint,
                race_time: t.race_time,
                fastest_lap: t.fastest_lap,
                splits: t.splits.clone(),
                lap_times: t.lap_times.clone(),
            })
            .collect(),
        cpx: s.cpx.clone(),
    }
}

/// Load race (`loadRace`): a saved game read into the race to start (difficulty Intermediate, as OpenMTM2 starts it)
/// and the state to put back once it runs, with each truck's crash code.
pub fn load(bytes: &[u8], catalog: &omc_rules::catalog::Catalog) -> Result<(omc_ui::bitmap::context::RaceRequest, (SavedRaceState, Vec<u32>)), String> {
    let trucks: Vec<omc_rules::catalog::CatalogTruck> = catalog.trucks.iter().filter(|t| !t.hidden).cloned().collect();
    let race = omc_rules::saved_race::read_saved_game(bytes, &catalog.tracks, &trucks)?;
    let req = omc_ui::bitmap::context::RaceRequest {
        track: race.track.key().to_string(),
        mode: race.track.race_type.clone(),
        laps: race.laps,
        difficulty: 1,
        opponents: race.opponents,
        weather: Some(race.weather),
        free_roam: false,
        truck: race.truck,
        setup: race.setup,
        demo: false,
        spectator: false,
        tournament: false,
        ai_speed: None,
        drag: None,
        net: None,
        game_mode: String::new(),
        ghost: None,
    };
    Ok((req, (race.saved, race.damage)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_state_goes_both_ways() {
        let s = omc_sim::session::SavedRace { clock: 4.5, start_time: 3.0, trucks: vec![omc_sim::session::SavedTruck { laps: 2, splits: vec![1.0], ..Default::default() }], cpx: None };
        assert_eq!(super::to_sim(&super::from_sim(&s)), s);
    }
}
