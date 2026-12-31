//! Setting up a race in the headset, ported from OpenMTM2 `src/game/vr/lobby.js`
//! (docs/VR.md, "Between races"). Pure.

use crate::catalog::{CatalogTrack, CatalogTruck};
use crate::menu_data::{race_length_label, race_type_name};
use crate::settings::WeatherChoice;
use crate::vr::menu::{cycle_index, VrMenu, VrMenuItem};
use crate::weather::{allowed_weathers, weather_allowed, weather_name_in, FIRST_PAIR};

/// The race types the VR lobby offers (`LOBBY_RACE_TYPES`).
pub const LOBBY_RACE_TYPES: [&str; 3] = ["circuit", "rally", "summit"];
/// A field is at most eight trucks, the player's among them.
pub const MAX_OPPONENTS: usize = 7;
const MAX_LENGTH: u32 = 99;

/// `count` opponents for a player in `player_truck`: stored ones first while still in the catalogue,
/// then the catalogue's own order (`opponentFiles`).
pub fn opponent_files(trucks: &[CatalogTruck], player_truck: &str, stored: &[String], count: usize) -> Vec<String> {
    let available: Vec<&str> = trucks.iter().map(|t| t.file.as_str()).filter(|f| !f.eq_ignore_ascii_case(player_truck)).collect();
    let mut picked: Vec<String> = Vec::new();
    for file in stored.iter().map(String::as_str).chain(available.iter().copied()) {
        if picked.len() >= count {
            break;
        }
        if available.iter().any(|a| a.eq_ignore_ascii_case(file)) && !picked.iter().any(|p| p.eq_ignore_ascii_case(file)) {
            if let Some(canon) = available.iter().find(|a| a.eq_ignore_ascii_case(file)) {
                picked.push((*canon).to_string());
            }
        }
    }
    picked
}

/// The lobby's mutable selection state (`createLobby`).
#[derive(Debug, Clone)]
pub struct LobbyState {
    pub tracks: Vec<CatalogTrack>,
    pub trucks: Vec<CatalogTruck>,
    pub track_index: usize,
    pub truck_index: usize,
    pub laps: u32,
    pub opponents: usize,
    pub stored_opponents: Vec<String>,
    pub weather: WeatherChoice,
}

/// The chosen race emitted when the player presses Start race in the VR lobby.
#[derive(Debug, Clone)]
pub struct LobbyStart {
    pub track: CatalogTrack,
    pub truck: CatalogTruck,
    pub laps: u32,
    pub opponents: Vec<String>,
    pub weather: WeatherChoice,
}

impl LobbyState {
    pub fn new(
        tracks: &[CatalogTrack],
        trucks: &[CatalogTruck],
        saved_track: Option<&str>,
        saved_truck: Option<&str>,
        saved_opponents: &[String],
        saved_opponent_count: Option<usize>,
        saved_weather: WeatherChoice,
    ) -> Option<Self> {
        let raceable: Vec<CatalogTrack> = tracks.iter().filter(|t| LOBBY_RACE_TYPES.contains(&t.race_type.as_str())).cloned().collect();
        if raceable.is_empty() || trucks.is_empty() {
            return None;
        }
        let track_index = saved_track
            .and_then(|f| raceable.iter().position(|t| t.key().eq_ignore_ascii_case(f)))
            .unwrap_or(0);
        let truck_index = saved_truck
            .and_then(|f| crate::truck_files::listed_truck(trucks, f))
            .and_then(|found| trucks.iter().position(|t| t.file == found.file))
            .unwrap_or(0);
        let laps = raceable[track_index].default_laps.clamp(1, MAX_LENGTH);
        let most = MAX_OPPONENTS.min(trucks.len().saturating_sub(1));
        let default_opp = saved_opponent_count.unwrap_or_else(|| if saved_opponents.is_empty() { 3.min(most) } else { saved_opponents.len() });
        let opponents = default_opp.min(most);
        let mut lobby = LobbyState {
            tracks: raceable,
            trucks: trucks.to_vec(),
            track_index,
            truck_index,
            laps,
            opponents,
            stored_opponents: saved_opponents.to_vec(),
            weather: saved_weather,
        };
        lobby.fit_weather();
        Some(lobby)
    }

    pub fn track(&self) -> &CatalogTrack {
        &self.tracks[self.track_index]
    }

    pub fn truck(&self) -> &CatalogTruck {
        &self.trucks[self.truck_index]
    }

    fn weathers(&self) -> Vec<WeatherChoice> {
        let allowed = allowed_weathers(self.track().weather_mask);
        let mut list: Vec<WeatherChoice> = allowed.into_iter().map(|w| WeatherChoice::Fixed(w as u32)).collect();
        let one = list.len() == 1;
        // With a weather at a time of its own among them once the Races screen chose one.
        if let WeatherChoice::Fixed(w) = self.weather {
            if w as i32 >= FIRST_PAIR && weather_allowed(w as i32, self.track().weather_mask) {
                list.push(self.weather);
            }
        }
        if !one {
            list.push(WeatherChoice::Random);
        }
        list
    }

    fn fit_weather(&mut self) {
        let list = self.weathers();
        if !list.contains(&self.weather) {
            self.weather = list.first().copied().unwrap_or(WeatherChoice::Fixed(0));
        }
    }

    /// Steps one of the lobby's choices (`track`, `laps`, `truck`, `opponents`, `weather`).
    pub fn step(&mut self, id: &str, dir: i32) {
        match id {
            "track" => {
                self.track_index = cycle_index(self.tracks.len(), self.track_index, dir);
                self.laps = self.track().default_laps.clamp(1, MAX_LENGTH);
                self.fit_weather();
            }
            "laps" => {
                let next = (self.laps as i32 + dir).clamp(1, MAX_LENGTH as i32) as u32;
                self.laps = next;
            }
            "truck" => {
                self.truck_index = cycle_index(self.trucks.len(), self.truck_index, dir);
            }
            "opponents" => {
                let most = MAX_OPPONENTS.min(self.trucks.len().saturating_sub(1)) as i32;
                self.opponents = (self.opponents as i32 + dir).clamp(0, most) as usize;
            }
            "weather" => {
                let list = self.weathers();
                let cur = list.iter().position(|w| *w == self.weather).unwrap_or(0);
                self.weather = list[cycle_index(list.len(), cur, dir)];
            }
            _ => {}
        }
    }

    pub fn start_choice(&self) -> LobbyStart {
        let track = self.track().clone();
        let truck = self.truck().clone();
        let opponents = opponent_files(&self.trucks, &truck.file, &self.stored_opponents, self.opponents);
        LobbyStart { track, truck, laps: self.laps, opponents, weather: self.weather }
    }

    /// Builds the `VrMenu` representation for the current lobby state, keeping `keep_index` selected.
    pub fn to_menu(&self, tr: &dyn Fn(&str) -> String, keep_index: Option<usize>) -> VrMenu {
        let track = self.track();
        let truck = self.truck();
        let most = MAX_OPPONENTS.min(self.trucks.len().saturating_sub(1));
        let weather_text = match self.weather {
            WeatherChoice::Random => tr("Random"),
            WeatherChoice::Fixed(w) => weather_name_in(w as i32, tr),
        };
        let items = vec![
            VrMenuItem::stepped("track", tr("Track"), track.name.clone()),
            VrMenuItem::stepped("laps", tr(race_length_label(&track.race_type)), self.laps.to_string()),
            VrMenuItem::stepped("truck", tr("Truck"), truck.name.clone()),
            VrMenuItem::stepped("opponents", tr("Opponents"), self.opponents.to_string()).with_disabled(most == 0),
            VrMenuItem::stepped("weather", tr("Weather"), weather_text),
            VrMenuItem::action("start", tr("Start race")),
            VrMenuItem::action("leave", tr("Leave VR")),
        ];
        let mut menu = VrMenu::new(tr("Race"), items, true).with_lines(vec![tr(race_type_name(&track.race_type))]);
        if let Some(i) = keep_index {
            menu.hover(i);
        }
        menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_tracks() -> Vec<CatalogTrack> {
        vec![
            CatalogTrack { file: "TPARK.SIT".into(), name: "Toxic Park".into(), race_type: "circuit".into(), default_laps: 3, weather_mask: Some(0xFF), ..Default::default() },
            CatalogTrack { file: "DRAG.SIT".into(), name: "Drag Strip".into(), race_type: "drag".into(), default_laps: 1, weather_mask: Some(1), ..Default::default() },
            CatalogTrack { file: "SUMMIT.SIT".into(), name: "Summit Rumble".into(), race_type: "summit".into(), default_laps: 5, weather_mask: Some(1), ..Default::default() },
        ]
    }

    fn sample_trucks() -> Vec<CatalogTruck> {
        vec![
            CatalogTruck { file: "BIGFOOT.TRK".into(), name: "Bigfoot".into(), ..Default::default() },
            CatalogTruck { file: "GRAVE.TRK".into(), name: "Grave Digger".into(), ..Default::default() },
            CatalogTruck { file: "CAROLINA.TRK".into(), name: "Carolina Crusher".into(), ..Default::default() },
        ]
    }

    #[test]
    fn filters_raceable_tracks_and_builds_start() {
        let mut lobby = LobbyState::new(&sample_tracks(), &sample_trucks(), None, None, &["CAROLINA.TRK".into()], Some(2), WeatherChoice::Random).unwrap();
        assert_eq!(lobby.tracks.len(), 2, "drag filtered out");
        assert_eq!(lobby.opponents, 2);
        let start = lobby.start_choice();
        assert_eq!(start.opponents, vec!["CAROLINA.TRK", "GRAVE.TRK"]);
        lobby.step("track", 1);
        assert_eq!(lobby.track().file, "SUMMIT.SIT");
        assert_eq!(lobby.laps, 5);
        assert_eq!(lobby.weather, WeatherChoice::Fixed(0), "weather fit to track mask");
    }
}
