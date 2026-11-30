//! Port of OpenMTM2's `src/game/timing.js`: the race HUD's Lead and Back gap (MONSTER_EXE_ANALYSIS.md 11, HUD
//! routine 0x52d8f0).
//!
//! In first place the row reads "Lead:" and compares the player with the truck in second; in any other place it
//! reads "Back:" and compares the player with the truck one place ahead. The gap is the two trucks' elapsed times at
//! the rear truck's last checkpoint (the game sums the segment times of the laps behind it and of the current lap up
//! to that checkpoint), shown without a sign as `%02d:%05.2f`.

use openphotex_sim::mtm2::RaceTruck;

/// Each truck's crossing log: `logs[i][k]` is the race time at which truck i passed its (k + 1)th checkpoint.
pub type CrossingLog = Vec<Vec<f64>>;

pub fn create_crossing_log(count: usize) -> CrossingLog {
    vec![Vec::new(); count]
}

/// Append the crossings made since the last look (`passed` checkpoints in all, `race_time` of the closed laps,
/// `splits` of the open one).
pub fn record_crossings(logs: &mut CrossingLog, race_trucks: &[RaceTruck]) {
    for (log, rt) in logs.iter_mut().zip(race_trucks) {
        if log.len() >= rt.passed {
            continue;
        }
        let now = rt.race_time + rt.splits.iter().fold(0.0, |a, x| a + x);
        while log.len() < rt.passed {
            log.push(now);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GapKind {
    Lead,
    Back,
}

/// The gap shown for truck `me`, or None when there is no one to compare with.
pub fn race_gap(trucks: &[RaceTruck], logs: &CrossingLog, me: usize) -> Option<(GapKind, f64)> {
    let mine = trucks.get(me)?;
    let lead = mine.place == 1;
    let want = if lead { 2 } else { mine.place.wrapping_sub(1) };
    let other = trucks.iter().position(|t| t.place == want)?;
    let (ahead, behind) = if lead { (me, other) } else { (other, me) };
    let kind = if lead { GapKind::Lead } else { GapKind::Back };
    let n = trucks[behind].passed;
    let (a, b) = if n >= 1 { (logs[ahead].get(n - 1), logs[behind].get(n - 1)) } else { (None, None) };
    match (a, b) {
        (Some(a), Some(b)) => Some((kind, (b - a).abs())),
        _ => Some((kind, 0.0)),
    }
}
