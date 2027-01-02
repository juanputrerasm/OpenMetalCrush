//! A saved Hall of Fame recording raced against live as a see-through ghost: the recording is compacted to
//! the human-driven truck (and the moved objects/crush/penalties), and the ghost follows it on the race's session
//! clock - so the countdown and the launch line up with the recording's own start, including the recorded grid slot
//! (`RaceConditions::start_slot`). The ghost uses the recorded truck's model and is drawn through the Time Attack
//! ghost pipeline (`RaceScene`, `RaceDraw::ghost`).

use crate::race_hud::MapGhost;
use omc_rules::extensions::time_attack::{GhostFrame, GhostPose};
use omc_rules::replay::{Playback, PlayedTruck};
use openphotex::mtm::replay::MtmReplay;

/// The axles' travel a replay draws them at (`createPlayback`'s `restTravel`; the ghost has no suspension history).
const REST_TRAVEL: f64 = -4.0;

/// A recorded run played live as a ghost, and the model of its truck in the race's built tracks.
pub struct LiveGhost {
    playback: Playback,
    model: usize,
    /// The recorded human driver's name and the recorded truck's catalogue name (for the course map).
    driver: String,
    truck_name: String,
}

impl LiveGhost {
    /// `model`: the index of the recorded truck's model among the race's built trucks; `world_ft`: the race's world.
    pub fn new(replay: &MtmReplay, model: usize, world_ft: f64) -> LiveGhost {
        let vehicle = replay.vehicles.first();
        LiveGhost {
            playback: Playback::new(replay, None, world_ft),
            model,
            driver: vehicle.map(|v| v.driver.clone()).unwrap_or_default(),
            truck_name: vehicle.map(|v| v.truck.clone()).unwrap_or_default(),
        }
    }

    /// The recorded truck's display name, when the catalogue has a nicer one than the replay's file name.
    pub fn with_truck_name(mut self, truck_name: String) -> Self {
        if !truck_name.is_empty() {
            self.truck_name = truck_name;
        }
        self
    }

    /// The model the ghost is drawn with.
    pub fn model(&self) -> usize {
        self.model
    }

    /// The ghost's pose at the race's session time (`SimFrame::time`), aligned with the recording's first frame.
    /// Before the recording starts it holds the first pose; after it ends it holds the last.
    pub fn frame(&self, session_time: f64) -> Option<GhostFrame> {
        let t = session_time - self.playback.start_time();
        let played = self.playback.at(t).trucks.first().copied().flatten()?;
        Some(frame_from_played(&played))
    }

    /// The ghost as the course map shows it, like another competitor. When its recorded driver has the same name
    /// as the human driver it is labelled `Ghost <name>` so the two map entries stay distinct.
    pub fn map_ghost(&self, frame: GhostFrame, human_driver: &str) -> MapGhost {
        let driver = if !self.driver.is_empty() && self.driver == human_driver {
            format!("Ghost {}", self.driver)
        } else {
            self.driver.clone()
        };
        MapGhost {
            pos: frame.pose.pos,
            heading: frame.pose.euler[2],
            truck_name: self.truck_name.clone(),
            driver,
        }
    }
}

/// A frame of the recorded human truck as a Time Attack-shaped ghost pose.
pub fn frame_from_played(t: &PlayedTruck) -> GhostFrame {
    GhostFrame {
        pose: GhostPose {
            pos: t.pos,
            euler: t.euler,
            axles: [(0.0, REST_TRAVEL); 2],
            steer: t.steer,
            rear_steer: t.rear_steer,
            tires: t.tires,
        },
        matrix: t.matrix,
    }
}

/// Seats a ghost's wheels on the drawn ground as a live truck is seated (`race_ground::seated`): the replay has no
/// axle-travel history, so without this the ghost's fixed rest travel can leave its wheels under a smoothed track.
pub fn seat_frame(
    mut frame: GhostFrame, ground: &crate::race_ground::RaceGround, seat: &crate::race_ground::Seat, ice_level_ft: Option<f64>,
) -> GhostFrame {
    let pose = omc_render::TruckPose {
        pos: frame.pose.pos,
        matrix: frame.matrix,
        axles: frame.pose.axles,
        steer: frame.pose.steer,
        rear_steer: frame.pose.rear_steer,
        tire_angles: frame.pose.tires,
        scale: 1.0,
    };
    let seated = crate::race_ground::seated(&pose, ground, seat, ice_level_ft);
    frame.pose.pos = seated.pos;
    frame.pose.axles = seated.axles;
    frame.pose.steer = seated.steer;
    frame.pose.rear_steer = seated.rear_steer;
    frame.pose.tires = seated.tire_angles;
    frame.matrix = seated.matrix;
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_rules::replay::{RecorderConfig, ReplayRecorder, TruckSnap};
    use openphotex::mtm::replay::MtmReplayVehicle;

    fn recorded() -> MtmReplay {
        let mut r = ReplayRecorder::new(RecorderConfig {
            level: "tpark.sit".into(),
            vehicles: vec![MtmReplayVehicle { truck: "BIGFOOT.TRK".into(), driver: "Ann".into() }],
            ..Default::default()
        });
        let snap = |x: f64| TruckSnap { pos: [x, 10.0, 100.0], bvel: [0.0, 0.0, 20.0], gear: 3, ..Default::default() };
        r.update(0.25, &[snap(10.0)], &[], &|_| 0, None, None);
        r.update(0.5, &[snap(20.0)], &[], &|_| 0, None, None);
        r.build(None)
    }

    #[test]
    fn ghost_follows_the_recording_on_the_race_session_clock() {
        let replay = recorded();
        let ghost = LiveGhost::new(&replay, 2, 8192.0);
        assert_eq!(ghost.model(), 2);
        let x = |t: f64| ghost.frame(t).expect("a ghost frame").pose.pos[0];
        // The recording's first frame is at 0.25 s session time (its countdown); before it the ghost holds that pose.
        assert!((x(0.0) - 10.0).abs() < 1e-6, "before the first frame: {}", x(0.0));
        assert!((x(0.25) - 10.0).abs() < 1e-6, "first frame: {}", x(0.25));
        // Halfway between the 0.25 s and 0.5 s frames (0.375 s session time) the pose is interpolated.
        assert!((x(0.375) - 15.0).abs() < 1e-6, "midpoint: {}", x(0.375));
        assert!((x(0.5) - 20.0).abs() < 1e-6, "second frame: {}", x(0.5));
        assert!((x(5.0) - 20.0).abs() < 1e-6, "after the recording holds the last pose: {}", x(5.0));
    }

    #[test]
    fn the_map_ghost_is_named_after_its_driver_and_prefixed_when_it_matches_the_human() {
        let replay = recorded();
        let ghost = LiveGhost::new(&replay, 2, 8192.0).with_truck_name("Bigfoot".into());
        let frame = ghost.frame(0.25).unwrap();
        let same = ghost.map_ghost(frame, "Ann");
        assert_eq!((same.driver.as_str(), same.truck_name.as_str()), ("Ghost Ann", "Bigfoot"));
        assert_eq!((same.pos, same.heading), (frame.pose.pos, frame.pose.euler[2]));
        let other = ghost.map_ghost(frame, "Bob");
        assert_eq!(other.driver, "Ann", "a recorded driver with another name is left as recorded");
    }
}
