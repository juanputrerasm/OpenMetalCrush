//! How a race ends, ported from OpenMTM2 `src/game/race-end.js` (MONSTER_EXE_ANALYSIS.md 5, "End of race"; 0x52ee50,
//! 0x52fb40). Finishing does not stop the race: the first truck home ends it for the others, who finish the lap they
//! are on; when the player finishes, the camera becomes the RaceCam on it, and moves to the best-placed truck still
//! racing when another finishes; 5 s after every truck has finished the results come. The port's guard: after the
//! player has finished it waits at most `WAIT_LIMIT_SECONDS` for computer trucks. A Summit Rumble ends with its round.

pub const END_COOLDOWN_SECONDS: f64 = 5.0;
pub const WAIT_LIMIT_SECONDS: f64 = 10.0;
/// A watched race is seen to its end: this long after the winner, the trucks still racing are run on fast.
pub const SPECTATOR_WAIT_SECONDS: f64 = 120.0;

/// A truck as the race end reads the race view.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EndTruck {
    pub finished: bool,
    pub out_of_race: bool,
    pub place: u32,
}

/// One tick's answer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EndState {
    pub done: bool,
    pub player_finished: bool,
    pub just_finished: bool,
    pub target: usize,
    pub waiting_for_humans: bool,
}

/// `createRaceEnd`.
#[derive(Debug, Clone, Default)]
pub struct RaceEnd {
    summit: bool,
    spectator: bool,
    humans: Vec<usize>,
    player_at: Option<f64>,
    all_at: Option<f64>,
    first_at: Option<f64>,
    target: usize,
    finished: Vec<bool>,
}

impl RaceEnd {
    pub fn new(summit: bool, spectator: bool, humans: Vec<usize>) -> RaceEnd {
        RaceEnd { summit, spectator, humans, ..Default::default() }
    }

    pub fn target(&self) -> usize {
        self.target
    }

    /// `leave(i)`: a human who left the race, not waited for any more (race-end.js `waitFor`; CP4,
    /// reply_to_kmaster_online_rooms_5.md Q11).
    pub fn leave(&mut self, i: usize) {
        self.humans.retain(|&h| h != i);
    }

    /// `update(race)`: the race's clock and its trucks.
    pub fn update(&mut self, clock: f64, trucks: &[EndTruck]) -> EndState {
        let target = self.target;
        let Some(me) = trucks.first() else { return EndState { target, ..Default::default() } };
        if self.spectator && !self.summit {
            if self.first_at.is_none() && trucks.iter().any(|t| t.finished) {
                self.first_at = Some(clock);
            }
            if self.all_at.is_none() && trucks.iter().all(|t| t.finished) {
                self.all_at = Some(clock);
            }
            let done = self.all_at.is_some_and(|a| clock - a >= END_COOLDOWN_SECONDS) || self.first_at.is_some_and(|f| clock - f >= SPECTATOR_WAIT_SECONDS);
            return EndState { done, target, ..Default::default() };
        }
        if self.summit {
            return EndState { done: me.finished, player_finished: me.finished, target, ..Default::default() };
        }
        if self.finished.len() < trucks.len() {
            self.finished.resize(trucks.len(), false);
        }
        let (mut just_finished, mut other) = (false, false);
        for (i, t) in trucks.iter().enumerate() {
            if t.finished && !self.finished[i] {
                self.finished[i] = true;
                if i == 0 {
                    just_finished = true;
                } else {
                    other = true;
                }
            }
        }
        if just_finished {
            self.player_at = Some(clock);
        }
        let Some(player_at) = self.player_at else { return EndState { target: 0, ..Default::default() } };
        if just_finished {
            self.target = 0;
        } else if other {
            let mut racing: Vec<(usize, &EndTruck)> = trucks.iter().enumerate().filter(|(_, t)| !t.finished).collect();
            racing.sort_by_key(|(_, t)| t.place);
            if let Some((i, _)) = racing.first() {
                self.target = *i;
            }
        }
        if self.all_at.is_none() && trucks.iter().all(|t| t.finished) {
            self.all_at = Some(clock);
        }
        let humans_done = !self.humans.iter().any(|&i| trucks.get(i).is_some_and(|t| !t.finished && !t.out_of_race));
        let done = self.all_at.is_some_and(|a| clock - a >= END_COOLDOWN_SECONDS) || (humans_done && clock - player_at >= WAIT_LIMIT_SECONDS);
        EndState { done, player_finished: true, just_finished, target: self.target, waiting_for_humans: !humans_done }
    }
}

/// The truck the camera is on after a tick's `update`, from the one it was on and the race end's target the tick
/// before: the end moves it only the tick the player finishes and when its target changes after that (`cameraAfterEnd`).
pub fn camera_after_end(current: usize, end: &EndState, last_target: usize) -> usize {
    if end.just_finished || end.target != last_target { end.target } else { current }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(finished: &[u8]) -> Vec<EndTruck> {
        finished.iter().enumerate().map(|(i, f)| EndTruck { finished: *f != 0, out_of_race: false, place: i as u32 + 1 }).collect()
    }

    // tests/race-end.test.mjs
    #[test]
    fn nothing_while_the_player_races() {
        let mut end = RaceEnd::default();
        let r = end.update(100.0, &view(&[0, 1, 0]));
        assert_eq!((r.done, r.player_finished, r.target), (false, false, 0));
    }

    #[test]
    fn the_player_finishing_sends_the_camera_to_the_racecam_once() {
        let mut end = RaceEnd::default();
        end.update(50.0, &view(&[0, 0, 0]));
        let first = end.update(60.0, &view(&[1, 0, 0]));
        assert_eq!((first.just_finished, first.player_finished, first.done), (true, true, false));
        assert!(!end.update(61.0, &view(&[1, 0, 0])).just_finished);
    }

    #[test]
    fn another_finish_moves_the_camera_to_the_best_placed_racer() {
        let mut end = RaceEnd::default();
        end.update(60.0, &view(&[1, 0, 0, 0]));
        assert_eq!(end.update(70.0, &view(&[1, 0, 1, 0])).target, 1);
        assert_eq!(end.update(80.0, &view(&[1, 1, 1, 0])).target, 3);
    }

    #[test]
    fn five_seconds_after_the_last_the_results_come() {
        let mut end = RaceEnd::default();
        end.update(60.0, &view(&[1, 0]));
        assert!(!end.update(62.0, &view(&[1, 1])).done);
        assert!(!end.update(62.0 + END_COOLDOWN_SECONDS - 0.1, &view(&[1, 1])).done);
        assert!(end.update(62.0 + END_COOLDOWN_SECONDS, &view(&[1, 1])).done);
    }

    #[test]
    fn a_stuck_cpu_truck_cannot_hold_the_results_back() {
        let mut end = RaceEnd::default();
        end.update(60.0, &view(&[1, 0]));
        assert!(!end.update(60.0 + WAIT_LIMIT_SECONDS - 1.0, &view(&[1, 0])).done);
        assert!(end.update(60.0 + WAIT_LIMIT_SECONDS, &view(&[1, 0])).done);
    }

    #[test]
    fn a_summit_rumble_ends_with_its_round() {
        let mut end = RaceEnd::new(true, false, vec![]);
        assert!(!end.update(100.0, &view(&[0, 0])).done);
        assert!(end.update(200.0, &view(&[1, 0])).done);
    }

    #[test]
    fn the_camera_keys_truck_stands_and_the_finish_takes_it_back() {
        let mut end = RaceEnd::default();
        let (mut camera, mut last) = (2usize, 0usize);
        let mut tick = |clock: f64, finished: &[usize], camera: &mut usize| {
            let trucks: Vec<EndTruck> = (0..3).map(|i| EndTruck { finished: finished.contains(&i), out_of_race: false, place: i as u32 + 1 }).collect();
            let e = end.update(clock, &trucks);
            *camera = camera_after_end(*camera, &e, last);
            last = e.target;
        };
        for c in 1..=5 {
            tick(c as f64, &[], &mut camera);
        }
        assert_eq!(camera, 2);
        tick(6.0, &[0], &mut camera);
        assert_eq!(camera, 0);
        camera = 1;
        tick(7.0, &[0], &mut camera);
        assert_eq!(camera, 1);
        tick(8.0, &[0, 1], &mut camera);
        assert_eq!(camera, 2);
    }

    #[test]
    fn a_network_race_no_longer_waits_for_a_human_who_left() {
        // CP4 Q11 (tests/race-end.test.mjs).
        let mut end = RaceEnd::new(false, false, vec![1]);
        let race = |mine: bool| [EndTruck { finished: mine, out_of_race: false, place: 1 }, EndTruck { finished: false, out_of_race: false, place: 2 }];
        end.update(50.0, &race(true));
        assert!(end.update(50.0 + WAIT_LIMIT_SECONDS, &race(true)).waiting_for_humans);
        end.leave(1);
        let r = end.update(50.0 + WAIT_LIMIT_SECONDS, &race(true));
        assert!(!r.waiting_for_humans);
        assert!(r.done);
    }
}
