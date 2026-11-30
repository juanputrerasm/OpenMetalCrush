//! Monster Demo's race, ported from OpenMTM2 `src/game/demo-pick.js`: a Circuit or a Rally picked at random from the
//! tracks the install has (hidden ones left out), with as many computer trucks as Options, Game, Computer opponents
//! says, or the player's own list from the Races screen when there is one.

use crate::catalog::{CatalogTrack, CatalogTruck};

pub const DEMO_RACE_TYPES: [&str; 2] = ["circuit", "rally"];

#[derive(Debug, Clone, PartialEq)]
pub struct DemoRace<'a> {
    pub track: &'a CatalogTrack,
    pub truck: String,
    pub opponents: Vec<String>,
}

/// `pickDemoRace`. `default_opponents` and `opponent_trucks` are the player's settings; `avoid` the track just shown.
pub fn pick_demo_race<'a>(
    tracks: &'a [CatalogTrack], trucks: &[CatalogTruck], default_opponents: Option<usize>, opponent_trucks: Option<&[String]>,
    player_truck: Option<&str>, avoid: Option<&str>, random: &mut dyn FnMut() -> f64,
) -> Option<DemoRace<'a>> {
    let races: Vec<&CatalogTrack> = tracks.iter().filter(|t| DEMO_RACE_TYPES.contains(&t.race_type.as_str()) && !t.hidden && !t.free_roam_only).collect();
    let fresh: Vec<&CatalogTrack> = if races.len() > 1 { races.iter().copied().filter(|t| Some(t.file.as_str()) != avoid).collect() } else { races };
    let shown: Vec<&CatalogTruck> = trucks.iter().filter(|t| !t.hidden).collect();
    let player = shown.iter().find(|t| Some(t.file.as_str()) == player_truck).or(shown.first())?;
    if fresh.is_empty() {
        return None;
    }
    let track = fresh[((random() * fresh.len() as f64).floor() as usize).min(fresh.len() - 1)];
    let count = default_opponents.unwrap_or(3).min(7);
    let opponents = match opponent_trucks {
        Some(list) => {
            let mut out: Vec<String> = Vec::new();
            for f in list {
                if shown.iter().any(|t| &t.file == f) && *f != player.file && !out.contains(f) {
                    out.push(f.clone());
                }
            }
            out.truncate(7);
            out
        }
        None => {
            let mut pool: Vec<String> = shown.iter().filter(|t| t.file != player.file && t.is_mtm()).map(|t| t.file.clone()).collect();
            let mut out = Vec::new();
            while out.len() < count && !pool.is_empty() {
                let k = ((random() * pool.len() as f64).floor() as usize).min(pool.len() - 1);
                out.push(pool.remove(k));
            }
            out
        }
    };
    Some(DemoRace { track, truck: player.file.clone(), opponents })
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/demo-pick.test.mjs.
    use super::*;

    fn tracks() -> Vec<CatalogTrack> {
        let t = |file: &str, race_type: &str, hidden: bool, free: bool| CatalogTrack { file: file.into(), race_type: race_type.into(), hidden, free_roam_only: free, ..Default::default() };
        vec![t("A.SIT", "circuit", false, false), t("B.SIT", "rally", false, false), t("C.SIT", "summit", false, false), t("D.SIT", "drag", false, false), t("WAR.SIT", "circuit", true, false), t("M.SIT", "rally", false, true)]
    }
    fn trucks() -> Vec<CatalogTruck> {
        (1..=9).map(|i| CatalogTruck { file: format!("T{i}"), game: Some("MTM".into()), ..Default::default() }).collect()
    }
    fn lcg() -> impl FnMut() -> f64 {
        let mut s = 7u32;
        move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            s as f64 / 4294967296.0
        }
    }

    #[test]
    fn a_circuit_or_a_rally() {
        let (tr, tk) = (tracks(), trucks());
        let mut seen = std::collections::BTreeSet::new();
        for k in 0..40 {
            let mut r = move || (k % 10) as f64 / 10.0;
            seen.insert(pick_demo_race(&tr, &tk, None, None, None, None, &mut r).unwrap().track.file.clone());
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["A.SIT", "B.SIT"]);
    }

    #[test]
    fn the_players_number_and_not_the_players_truck() {
        let (tr, tk) = (tracks(), trucks());
        for n in [0, 2, 5] {
            let p = pick_demo_race(&tr, &tk, Some(n), None, Some("T3"), None, &mut lcg()).unwrap();
            assert_eq!(p.opponents.len(), n);
            assert_eq!(p.truck, "T3");
            assert!(!p.opponents.contains(&"T3".to_string()));
        }
        assert_eq!(pick_demo_race(&tr, &tk, None, None, None, None, &mut lcg()).unwrap().opponents.len(), 3);
        let own = ["T5".to_string(), "T6".to_string()];
        assert_eq!(pick_demo_race(&tr, &tk, Some(3), Some(&own), Some("T1"), None, &mut lcg()).unwrap().opponents, own);
    }

    #[test]
    fn the_next_demo_is_on_another_track() {
        let (tr, tk) = (tracks(), trucks());
        for k in 0..10 {
            let mut r = move || k as f64 / 10.0;
            assert_eq!(pick_demo_race(&tr, &tk, None, None, None, Some("A.SIT"), &mut r).unwrap().track.file, "B.SIT");
        }
    }
}
