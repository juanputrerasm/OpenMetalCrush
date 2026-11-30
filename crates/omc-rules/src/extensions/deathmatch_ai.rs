//! Deathmatch's computer drivers, ported from OpenMTM2 `src/game/extensions/deathmatch-ai.js` (docs/EXTENSIONS.md):
//! there is no race to drive, so they hunt. Each picks its prey (the weakest and the leader first, nearer better, never
//! a truck just set down), keeps it a while, chases it as Tag's It does, rams it from close in at speed, and backs off
//! after a hit to come again, since a fight pushed on counts less and less (Combat's ENGAGE). Hurt, it runs from the
//! nearest truck unless its aggression is High.

/// How far a prey may be, by aggression (past it the nearest is hunted all the same).
pub fn reach_ft(aggression: &str) -> f64 {
    match aggression {
        "low" => 500.0,
        "high" => 1600.0,
        _ => 900.0,
    }
}
/// How long a prey is kept (at least, at most); how much better another must score to take over.
pub const KEEP_S: [f64; 2] = [6.0, 10.0];
pub const SWITCH_BY: f64 = 1.0;
/// From how near a chase becomes a ram, how fast a ram and a chase are driven.
pub const RAM_FT: f64 = 150.0;
pub const RAM_FT_S: f64 = 110.0;
pub const CHASE_FT_S: f64 = 90.0;
/// How long a truck backs off after a hit, by aggression, and how far.
pub fn back_s(aggression: &str) -> f64 {
    match aggression {
        "low" => 3.0,
        "high" => 1.2,
        _ => 2.0,
    }
}
pub const BACK_FT: f64 = 60.0;
/// Under this share of its hit points a truck runs (none at High), until it has `CALM_HP` again or is cornered.
pub fn flee_hp(aggression: &str) -> f64 {
    match aggression {
        "low" => 0.45,
        "high" => 0.0,
        _ => 0.3,
    }
}
pub const CALM_HP: f64 = 0.6;
pub const CORNERED_FT: f64 = 40.0;

/// A driver's memory: its prey and until when, when it backs off till, whether it is running (`createHunter`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hunter {
    pub prey: i64,
    pub until: f64,
    pub back_until: f64,
    pub fleeing: bool,
}

pub fn create_hunter() -> Hunter {
    Hunter { prey: -1, until: 0.0, back_until: 0.0, fleeing: false }
}

/// Another truck as the hunter sees it: `{ index, pos, vel, hp, wheels, leader, running, protected }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prey {
    pub index: usize,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub hp: f64,
    pub wheels: usize,
    pub leader: bool,
    pub running: bool,
    pub protected: bool,
}

fn dist(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (b[0] - a[0]).hypot(b[2] - a[2])
}

/// How much the hunter at `pos` wants prey `o` (`preyScore`).
pub fn prey_score(pos: &[f64; 3], o: &Prey, reach: f64) -> f64 {
    (4.0 - o.wheels as f64) * 2.0 + (1.0 - o.hp) * 3.0 + if o.leader { 1.0 } else { 0.0 } - dist(pos, &o.pos) / reach
}

/// The prey for the hunter at `pos` (`pickPrey`): the best within reach, else the nearest; a running truck not
/// protected only. -1 with none.
pub fn pick_prey(pos: &[f64; 3], others: &[Prey], aggression: &str) -> i64 {
    let reach = reach_ft(aggression);
    let (mut best, mut best_score, mut nearest, mut nearest_d) = (-1i64, f64::NEG_INFINITY, -1i64, f64::INFINITY);
    for o in others {
        if !o.running || o.protected {
            continue;
        }
        let d = dist(pos, &o.pos);
        if d < nearest_d {
            nearest_d = d;
            nearest = o.index as i64;
        }
        if d > reach {
            continue;
        }
        let score = prey_score(pos, o, reach);
        if score > best_score {
            best_score = score;
            best = o.index as i64;
        }
    }
    if best >= 0 {
        best
    } else {
        nearest
    }
}

/// What a hunter does now (`hunterStep`'s `mode`), and to whom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HuntMode {
    Flee,
    Back,
    Ram,
    Chase,
    Wander,
}

/// One step of a hunter (`hunterStep`): `pos` and `hp` its own, `roll` a random number in [0, 1) (the prey's keep).
pub fn hunter_step(memory: &mut Hunter, pos: &[f64; 3], hp: f64, others: &[Prey], now: f64, roll: f64, aggression: &str) -> (HuntMode, i64) {
    let mut nearest: Option<&Prey> = None;
    for o in others.iter().filter(|o| o.running) {
        if nearest.is_none_or(|n| dist(pos, &o.pos) < dist(pos, &n.pos)) {
            nearest = Some(o);
        }
    }
    // Hurt: run from the nearest truck, unless cornered (it then fights).
    if hp < flee_hp(aggression) {
        memory.fleeing = true;
    } else if hp >= CALM_HP {
        memory.fleeing = false;
    }
    if let (true, Some(n)) = (memory.fleeing, nearest) {
        if dist(pos, &n.pos) > CORNERED_FT {
            return (HuntMode::Flee, n.index as i64);
        }
    }
    let reach = reach_ft(aggression);
    let current = others.iter().find(|o| o.index as i64 == memory.prey).copied();
    let keep = current.is_some_and(|c| c.running && !c.protected && now < memory.until);
    let best = pick_prey(pos, others, aggression);
    if !keep {
        memory.prey = best;
        memory.until = now + KEEP_S[0] + (KEEP_S[1] - KEEP_S[0]) * roll;
    } else if best >= 0 && best != memory.prey {
        // A much better prey takes over.
        let other = others.iter().find(|o| o.index as i64 == best).expect("picked from the others");
        if prey_score(pos, other, reach) > prey_score(pos, &current.expect("kept"), reach) + SWITCH_BY {
            memory.prey = best;
            memory.until = now + KEEP_S[0] + (KEEP_S[1] - KEEP_S[0]) * roll;
        }
    }
    if memory.prey < 0 {
        return (HuntMode::Wander, -1);
    }
    let prey = others.iter().find(|o| o.index as i64 == memory.prey).expect("the prey is among the others");
    if now < memory.back_until {
        return (HuntMode::Back, prey.index as i64);
    }
    (if dist(pos, &prey.pos) <= RAM_FT { HuntMode::Ram } else { HuntMode::Chase }, prey.index as i64)
}

/// A hit landed on its prey: the hunter backs off before it comes again (`hunterHit`).
pub fn hunter_hit(memory: &mut Hunter, now: f64, aggression: &str) {
    if now >= memory.back_until {
        memory.back_until = now + back_s(aggression);
    }
}

/// Where a truck backing off from `from` drives: `BACK_FT` straight away from it (`backPoint`).
pub fn back_point(pos: &[f64; 3], from: &[f64; 3]) -> [f64; 3] {
    let (dx, dz) = (pos[0] - from[0], pos[2] - from[2]);
    let d = dx.hypot(dz);
    let d = if d == 0.0 { 1.0 } else { d };
    [pos[0] + (dx / d) * BACK_FT, pos[1], pos[2] + (dz / d) * BACK_FT]
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/deathmatch.test.mjs "a computer hunter picks the weakest prey in reach, never a protected one,
    // keeps it, rams close in and backs off after a hit".
    use super::*;

    fn o(index: usize, x: f64) -> Prey {
        Prey { index, pos: [x, 0.0, 0.0], vel: [0.0; 3], hp: 1.0, wheels: 4, leader: false, running: true, protected: false }
    }

    #[test]
    fn a_computer_hunter() {
        let me = [0.0; 3];
        assert_eq!(pick_prey(&me, &[o(1, 200.0), Prey { hp: 0.2, ..o(2, 300.0) }], "normal"), 2, "the weaker one");
        assert_eq!(pick_prey(&me, &[Prey { protected: true, ..o(1, 200.0) }, o(2, 300.0)], "normal"), 2);
        assert_eq!(pick_prey(&me, &[o(1, 5000.0), o(2, 3000.0)], "normal"), 2, "out of reach: the nearest");
        assert_eq!(pick_prey(&me, &[Prey { running: false, ..o(1, 200.0) }], "normal"), -1);
        let mut m = create_hunter();
        assert_eq!(hunter_step(&mut m, &me, 1.0, &[o(1, 600.0), o(2, 700.0)], 0.0, 0.0, "normal"), (HuntMode::Chase, 1));
        assert_eq!(hunter_step(&mut m, &me, 1.0, &[o(1, 600.0), o(2, 590.0)], 1.0, 0.0, "normal").1, 1, "kept");
        assert_eq!(hunter_step(&mut m, &me, 1.0, &[o(1, 100.0), o(2, 590.0)], 2.0, 0.5, "normal").0, HuntMode::Ram);
        hunter_hit(&mut m, 2.0, "normal");
        assert_eq!(hunter_step(&mut m, &me, 1.0, &[o(1, 100.0), o(2, 590.0)], 3.0, 0.5, "normal").0, HuntMode::Back);
        assert_eq!(hunter_step(&mut m, &me, 1.0, &[o(1, 100.0), o(2, 590.0)], 2.0 + back_s("normal") + 0.1, 0.5, "normal").0, HuntMode::Ram);
        assert_eq!(back_point(&[0.0; 3], &[10.0, 0.0, 0.0]), [-BACK_FT, 0.0, 0.0]);
        assert_eq!(hunter_step(&mut create_hunter(), &me, 0.2, &[o(1, 300.0)], 0.0, 0.5, "normal").0, HuntMode::Flee);
        assert_eq!(hunter_step(&mut create_hunter(), &me, 0.2, &[o(1, 300.0)], 0.0, 0.5, "high").0, HuntMode::Chase);
        assert_eq!(hunter_step(&mut create_hunter(), &me, 1.0, &[], 0.0, 0.5, "normal").0, HuntMode::Wander);
    }
}
