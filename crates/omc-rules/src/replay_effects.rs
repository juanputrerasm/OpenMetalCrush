//! What a replay does not record, read off the picture, ported from OpenMTM2 `src/game/replay-effects.js`
//! (docs/VISUALS.md, "In a replay"). The game's replay keeps where each truck was, how it lay and how its wheels were
//! turned; it keeps nothing of which wheels were on the ground or of what the hull struck. Dust, tracks, sparks and the
//! hull's knock need both, so in a replay they are taken from where the drawn truck is against the drawn ground.

use std::collections::HashMap;

/// A wheel is on the ground when its tread is within this of it, feet.
pub const ON_GROUND_FT: f64 = 0.35;
/// A hull point is down on the ground when it is within this of it, feet; and it struck it when it came down this fast,
/// ft/s.
pub const HULL_DOWN_FT: f64 = 0.25;
pub const HULL_STRIKE_FT_PER_S: f64 = 8.0;
/// A hull has twelve points (MONSTER_EXE_ANALYSIS.md 10).
const ZONES: u32 = 12;

/// A hull contact as the simulation would report it: `steps` of a sixtieth of a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub zone: u32,
    pub steps: u32,
    pub force: f64,
}

/// The hull contacts of one truck for a frame of film (`replayContacts`). `hull(zone)` is where hull point `zone` (1 to
/// 12) is in the world, game feet; `ground(x, z, y)` what a point at (x, y, z) stands over; `last` this truck's own map
/// from frame to frame (how high each point was), which is updated; `dt` the frame's length in seconds of film.
pub fn replay_contacts(hull: &dyn Fn(u32) -> Option<[f64; 3]>, ground: &dyn Fn(f64, f64, f64) -> f64, last: &mut HashMap<u32, f64>, dt: f64) -> Vec<Contact> {
    let mut out = Vec::new();
    for zone in 1..=ZONES {
        let Some(at) = hull(zone) else { continue };
        let over = at[1] - ground(at[0], at[2], at[1]);
        let before = last.insert(zone, over);
        if over > HULL_DOWN_FT {
            continue;
        }
        // How fast it came down on the ground, if it was off it a frame ago.
        let fall = match before {
            Some(b) if b > HULL_DOWN_FT && dt > 0.0 => (b - over) / dt,
            _ => 0.0,
        };
        out.push(Contact { zone, steps: ((dt * 60.0).round() as u32).max(1), force: if fall >= HULL_STRIKE_FT_PER_S { fall * 60.0 } else { 0.0 } });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(_: f64, _: f64, _: f64) -> f64 {
        10.0
    }

    #[test]
    fn a_point_down_is_a_contact() {
        let mut last = HashMap::new();
        let hull = |zone: u32| Some([100.0, if zone == 3 { 10.1 } else if zone == 4 { 10.4 } else { 14.0 }, 200.0]);
        let c = replay_contacts(&hull, &flat, &mut last, 1.0 / 30.0);
        assert_eq!(c, [Contact { zone: 3, steps: 2, force: 0.0 }]);
        assert!((last[&4] - 0.4).abs() < 1e-9);
        assert_eq!(last.len(), 12);
        assert!(replay_contacts(&|_| None, &flat, &mut HashMap::new(), 1.0 / 60.0).is_empty());
    }

    #[test]
    fn a_hard_fall_strikes() {
        let mut last = HashMap::from([(1, 0.8), (2, 0.3)]);
        let hull = |zone: u32| Some(if zone <= 2 { [0.0, 10.0, 0.0] } else { [0.0, 20.0, 0.0] });
        let c = replay_contacts(&hull, &flat, &mut last, 1.0 / 60.0);
        assert_eq!(c.len(), 2);
        assert!((c[0].force - 48.0 * 60.0).abs() < 1e-6);
        assert!((c[1].force - 18.0 * 60.0).abs() < 1e-6);
        let down = |_| Some([0.0, 10.0, 0.0]);
        let slow = replay_contacts(&down, &flat, &mut HashMap::from([(1, 0.3)]), 0.1);
        assert_eq!(slow.iter().find(|c| c.zone == 1).unwrap().force, 0.0);
        assert_eq!(replay_contacts(&down, &flat, &mut HashMap::from([(1, 0.0)]), 1.0 / 60.0)[0].force, 0.0);
        assert_eq!(replay_contacts(&down, &flat, &mut HashMap::from([(1, 2.0)]), 0.0)[0], Contact { zone: 1, steps: 1, force: 0.0 });
    }
}
