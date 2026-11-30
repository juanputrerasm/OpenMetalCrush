//! The sounds of a replay, rebuilt from what its records keep, ported from OpenMTM2 `src/game/replay-sound.js`
//! (MONSTER_EXE_ANALYSIS.md, "Instant replay and demos").
//!
//! A record keeps a truck's place, velocity, throttle, brakes and gear, not its engine speed or what its tires stand
//! on, so each truck's sound frame (the `TruckSound` the truck audio reads) is made from those: the engine speed as the
//! drive turns it (MTM2_PHYSICS.md 5.2), `|transfer * ratio * v * 60 / (r * 2 pi)|` for a wheel of radius `r` at the
//! body-forward speed `v`, at least idle, and in Park or Neutral (or with every wheel off the ground) the throttle's
//! share of the top, followed smoothly; the throttle, brakes and gear; and what the screen finds from the picture
//! (`ReplayExtras`). Corner skids need the tires' grip, which nothing keeps, and are left out.

use crate::replay::PlayedTruck;
use crate::sound_model::{TireSound, TruckSound};
use openphotex_sim::mtm2::{ENGINE, GEAR_RATIOS};
use std::f64::consts::PI;

/// The Garage's default transfer gear (setting 1500, A 8.5): a replay does not keep the truck's setup.
const DEFAULT_TRANSFER: f64 = 1.185;
/// How quickly the engine speed follows its target, per second.
const RPM_FOLLOW: f64 = 6.0;

/// The engine speed a truck's wheels turn it to at `speed` (ft/s) in `gear`, with `throttle` for Park and Neutral.
pub fn replay_rpm(speed: f64, gear: i32, throttle: f64, radius_ft: f64, transfer: f64) -> f64 {
    let ratio = usize::try_from(gear).ok().and_then(|g| GEAR_RATIOS.get(g)).copied().unwrap_or(0.0);
    let target = if ratio == 0.0 { throttle * ENGINE.max_rpm } else { ((transfer * ratio * speed * 60.0) / (radius_ft.max(0.5) * 2.0 * PI)).abs() };
    target.clamp(ENGINE.idle_rpm, ENGINE.max_rpm)
}

fn rpm_of(p: &PlayedTruck, radius: f64) -> f64 {
    replay_rpm(p.forward, p.gear, p.throttle, radius, DEFAULT_TRANSFER)
}

/// What the screen reads off the picture for a truck: each wheel on the ground or not and the surface under it, the
/// vertical speed, whether it is in water, its height, and a hull's hard landing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReplayExtras {
    pub tires: Option<[TireSound; 4]>,
    pub vy: f64,
    pub in_water: bool,
    pub clearance: f64,
    pub impact: f64,
}

/// The trucks' sound frames for the film (`createReplaySound`).
#[derive(Debug, Clone)]
pub struct ReplaySound {
    radii: Vec<f64>,
    rpm: Vec<f64>,
}

impl ReplaySound {
    /// `radii`: each truck's wheel radius, feet.
    pub fn new(radii: Vec<f64>) -> ReplaySound {
        let rpm = vec![ENGINE.idle_rpm; radii.len()];
        ReplaySound { radii, rpm }
    }

    fn radius(&self, i: usize) -> f64 {
        self.radii.get(i).copied().unwrap_or(2.75)
    }

    /// `trucks`: the playback's poses; `dt` the film's seconds since the last frame; `extras[i]` truck i's.
    pub fn frame(&mut self, trucks: &[Option<PlayedTruck>], dt: f64, weather: i32, extras: &[ReplayExtras]) -> Vec<Option<TruckSound>> {
        if self.rpm.len() < trucks.len() {
            self.rpm.resize(trucks.len(), ENGINE.idle_rpm);
        }
        (0..trucks.len())
            .map(|i| {
                let p = trucks[i]?;
                let x = extras.get(i).copied().unwrap_or_default();
                let airborne = x.tires.map(|t| t.iter().filter(|t| !t.on_ground).count()).unwrap_or(0);
                // All four wheels in the air: nothing turns the engine but the throttle.
                let r = self.radius(i);
                let target = if airborne == 4 { replay_rpm(0.0, 0, p.throttle, r, DEFAULT_TRANSFER) } else { rpm_of(&p, r) };
                self.rpm[i] += (target - self.rpm[i]) * (dt * RPM_FOLLOW).min(1.0);
                Some(TruckSound {
                    weather,
                    in_water: x.in_water,
                    vy: x.vy,
                    rpm: self.rpm[i],
                    throttle: p.throttle,
                    brake: p.brake,
                    gear: p.gear,
                    airborne,
                    forward: p.forward,
                    speed: p.speed,
                    impact: x.impact,
                    crash: 0.0,
                    hit: None,
                    clearance: x.clearance,
                    tires: x.tires.unwrap_or_default(),
                    heli: false,
                    heli_teryl: false,
                    heli_pos: None,
                })
            })
            .collect()
    }

    /// A jump in the film: each engine starts from where its truck then is.
    pub fn reset(&mut self, trucks: &[Option<PlayedTruck>]) {
        for (i, p) in trucks.iter().enumerate() {
            if let Some(p) = p {
                let r = self.radius(i);
                if self.rpm.len() <= i {
                    self.rpm.resize(i + 1, ENGINE.idle_rpm);
                }
                self.rpm[i] = rpm_of(p, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn truck(speed: f64, forward: f64, gear: i32, throttle: f64) -> PlayedTruck {
        PlayedTruck { pos: [0.0; 3], matrix: [0.0; 9], euler: [0.0; 3], tires: [0.0; 4], steer: 0.0, rear_steer: 0.0, gear, course: 0, speed, throttle, forward, brake: 0.0 }
    }

    #[test]
    fn rpm_as_the_drive_turns_it() {
        let expected = (1.185 * 40.467 * 20.0 * 60.0) / (2.75 * 2.0 * PI);
        assert!((replay_rpm(20.0, 4, 1.0, 2.75, DEFAULT_TRANSFER) - expected).abs() < 1e-9);
        assert_eq!(replay_rpm(0.0, 4, 1.0, 2.75, DEFAULT_TRANSFER), 800.0);
        assert_eq!(replay_rpm(0.0, 1, 0.5, 2.75, DEFAULT_TRANSFER), 4250.0);
        assert_eq!(replay_rpm(500.0, 4, 1.0, 2.75, DEFAULT_TRANSFER), 8500.0);
    }

    #[test]
    fn follows_smoothly_and_resets() {
        let mut s = ReplaySound::new(vec![2.75, 2.75]);
        let t = truck(20.0, 20.0, 4, 1.0);
        let f = s.frame(&[Some(t), None], 0.05, 0, &[]);
        assert!(f[1].is_none());
        let first = f[0].unwrap();
        assert!(first.rpm > 800.0 && first.rpm < replay_rpm(20.0, 4, 1.0, 2.75, DEFAULT_TRANSFER));
        assert_eq!(first.gear, 4);
        s.reset(&[Some(t)]);
        assert!((s.frame(&[Some(t)], 0.0, 0, &[])[0].unwrap().rpm - replay_rpm(20.0, 4, 1.0, 2.75, DEFAULT_TRANSFER)).abs() < 1e-9);
    }

    #[test]
    fn forward_speed_and_free_rev() {
        let mut s = ReplaySound::new(vec![2.75]);
        let falling = truck(60.0, 10.0, 4, 1.0);
        s.reset(&[Some(falling)]);
        assert!((s.frame(&[Some(falling)], 0.0, 0, &[])[0].unwrap().rpm - replay_rpm(10.0, 4, 1.0, 2.75, DEFAULT_TRANSFER)).abs() < 1e-9);
        let air = ReplayExtras { tires: Some([TireSound { on_ground: false, surface: 200, ..Default::default() }; 4]), ..Default::default() };
        let f = s.frame(&[Some(falling)], 10.0, 0, &[air])[0].unwrap();
        assert_eq!(f.airborne, 4);
        assert!((f.rpm - replay_rpm(0.0, 0, 1.0, 2.75, DEFAULT_TRANSFER)).abs() < 1.0);
    }

    #[test]
    fn carries_what_the_picture_shows() {
        let mut s = ReplaySound::new(vec![2.75]);
        let tires = [TireSound { on_ground: true, surface: 1100, ..Default::default() }; 4];
        let t = PlayedTruck { brake: 0.8, ..truck(20.0, 20.0, 4, 0.0) };
        let f = s.frame(&[Some(t)], 0.016, 0, &[ReplayExtras { tires: Some(tires), vy: -12.0, in_water: true, clearance: 3.0, impact: 1200.0 }])[0].unwrap();
        assert_eq!(f.brake, 0.8);
        assert_eq!(f.airborne, 0);
        assert_eq!(f.tires, tires);
        assert!(f.in_water);
        assert_eq!(f.vy, -12.0);
        assert_eq!(f.impact, 1200.0);
    }
}
