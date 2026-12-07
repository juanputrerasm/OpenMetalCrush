//! A missed checkpoint held while the truck is still near it (an OMC departure, user 2026-12-07; logged in
//! docs/OPENMTM2_BUGS.md).
//!
//! The race rules (MTM2_PHYSICS.md 14.24, `0x485af0`) call a checkpoint missed on the first tick a hull point
//! crosses the detector without the gate. A truck whose leading point is under a raised gate (a low car) or just past
//! its side edge is then "missed" one tick and through the gate the next. Community Patch 4 2.0.52.4 holds a split
//! checkpoint's miss while the truck is still near any copy (OpenMTM2 docs/CP4_ENGINE_UPDATES.md 8.2); the session
//! applies that hold to every checkpoint: the miss is acted on (a computer truck's helicopter, the player's warning,
//! the drive back) only once the truck has left the checkpoint's reach without passing it. A pass meanwhile clears it.
//!
//! "Near" is the race rules' own sphere pretest: `|truck - detector| < (detector radius + truck radius) * 2`.

/// One truck's miss, as the session holds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MissHold {
    /// No miss: the race state is not a miss.
    #[default]
    Clear,
    /// The rules report a miss of `checkpoint`; the truck is still near it. `segment` is the course segment it was on
    /// when it missed, the one a lift takes it toward.
    Held { checkpoint: usize, segment: usize },
    /// The miss stands: the truck left the checkpoint's reach without passing it.
    Reported,
}

impl MissHold {
    /// Whether the miss stands (what the warning, the helicopter and the drive back read).
    pub fn reported(self) -> bool {
        self == MissHold::Reported
    }
}

/// The hold after a race tick. `missed`: the race state is a miss (3); `checkpoint`: the truck's next checkpoint;
/// `near`: the truck is within that checkpoint's reach; `segment`: its course segment before the tick. Returns the
/// new hold and, when the miss has just come to stand, the segment it was missed from.
pub fn update_miss_hold(hold: MissHold, missed: bool, checkpoint: usize, near: bool, segment: usize) -> (MissHold, Option<usize>) {
    if !missed {
        return (MissHold::Clear, None);
    }
    let (held_at, from) = match hold {
        MissHold::Reported => return (MissHold::Reported, None),
        MissHold::Held { checkpoint: c, segment: s } if c == checkpoint => (c, s),
        _ => (checkpoint, segment),
    };
    if near {
        (MissHold::Held { checkpoint: held_at, segment: from }, None)
    } else {
        (MissHold::Reported, Some(from))
    }
}

/// The race rules' sphere pretest (`0x485af0` step 1): a truck at `pos` of radius `truck_radius` is near a detector
/// at `centre` of bounding radius `radius`.
pub fn near_checkpoint(pos: &[f64; 3], centre: &[f64; 3], radius: f64, truck_radius: f64) -> bool {
    let d = ((pos[0] - centre[0]).powi(2) + (pos[1] - centre[1]).powi(2) + (pos[2] - centre[2]).powi(2)).sqrt();
    d < (radius + truck_radius) * openphotex_sim::mtm2::SPHERE_PRETEST_FACTOR
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_miss_followed_by_a_pass_while_near_is_never_reported() {
        // The tick the low car's nose is in the detector under the gate: a miss, held.
        let (h, report) = update_miss_hold(MissHold::Clear, true, 1, true, 7);
        assert_eq!((h, report), (MissHold::Held { checkpoint: 1, segment: 7 }, None));
        assert!(!h.reported());
        // The next tick its roof crosses the gate: the rules' state is a pass, the hold clears.
        let (h, report) = update_miss_hold(h, false, 2, true, 7);
        assert_eq!((h, report), (MissHold::Clear, None));
    }

    #[test]
    fn a_real_miss_stands_once_the_truck_leaves_the_checkpoint() {
        let (h, _) = update_miss_hold(MissHold::Clear, true, 3, true, 10);
        // Still near: held, whatever segment it has driven on to; the lift goes to the one it missed from.
        let (h, report) = update_miss_hold(h, true, 3, true, 11);
        assert_eq!((h, report), (MissHold::Held { checkpoint: 3, segment: 10 }, None));
        let (h, report) = update_miss_hold(h, true, 3, false, 12);
        assert_eq!((h, report), (MissHold::Reported, Some(10)));
        assert!(h.reported());
        // Reported once: it stays, with nothing more to act on, until the state changes.
        assert_eq!(update_miss_hold(h, true, 3, false, 12), (MissHold::Reported, None));
        assert_eq!(update_miss_hold(h, true, 3, true, 12), (MissHold::Reported, None));
        assert_eq!(update_miss_hold(h, false, 4, true, 12), (MissHold::Clear, None));
    }

    #[test]
    fn a_miss_reported_away_from_the_checkpoint_stands_at_once() {
        // A split checkpoint's miss (the rules hold it themselves until the truck is near no copy).
        assert_eq!(update_miss_hold(MissHold::Clear, true, 0, false, 4), (MissHold::Reported, Some(4)));
    }

    #[test]
    fn near_is_the_rules_sphere_pretest() {
        // Detector radius 134 ft, truck radius 10 ft: reach (134 + 10) * 2 = 288 ft.
        assert!(near_checkpoint(&[287.0, 0.0, 0.0], &[0.0; 3], 134.0, 10.0));
        assert!(!near_checkpoint(&[288.0, 0.0, 0.0], &[0.0; 3], 134.0, 10.0));
    }
}
