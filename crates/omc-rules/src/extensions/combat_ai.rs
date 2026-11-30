//! Combat's computer drivers, ported from OpenMTM2 `src/game/extensions/combat-ai.js` (docs/EXTENSIONS.md): they race
//! the course (the course's autopilot), and break off to ram a truck ahead of them when it pays: when they are in good
//! shape, the target is near and ahead, and the dice of their aggression allow it; never off the grid, in the race's
//! first seconds. The weakest truck is the favourite target, then the leader. A ram is aimed where the target will be,
//! at its rear corner, and broken off after `RAM_S` or when the target is behind. They repair when they have lost a
//! wheel or are hurt and the credits allow it.

use super::combat::REPAIR_WHEEL;
use serde_json::Value;
use std::f64::consts::PI;

/// The figures (`COMBAT_AI`): see combat-ai.js.
pub const REACH_FT: f64 = 220.0;
pub const CONE_RAD: f64 = 0.9;
pub const FIT_HP: f64 = 0.4;
pub const FIT_ENGINE: f64 = 0.3;
pub const RAM_S: f64 = 4.0;
pub const REST_S: f64 = 10.0;
pub const START_S: f64 = 15.0;
pub const SPEED_FT_S: f64 = 110.0;
pub const REAR_FT: f64 = 5.0;

/// The odds per second of starting a ram on a fit target, by aggression.
pub fn chance(aggression: &str) -> f64 {
    match aggression {
        "low" => 0.04,
        "high" => 0.35,
        _ => 0.12,
    }
}

/// A computer truck repairs with a wheel gone, or under these shares of its hit points or its engine (`REPAIR_AT`).
pub const REPAIR_AT_HP: f64 = 0.35;
pub const REPAIR_AT_ENGINE: f64 = 0.3;

fn wrap_pi(a: f64) -> f64 {
    let a = (a + PI) % (PI * 2.0);
    (if a < 0.0 { a + PI * 2.0 } else { a }) - PI
}

/// A driver's memory (`createCombatDriver`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatDriver {
    pub target: i64,
    pub until: f64,
    pub rest_until: f64,
}

pub fn create_combat_driver() -> CombatDriver {
    CombatDriver { target: -1, until: 0.0, rest_until: 0.0 }
}

/// The attacker (`self`): `{ pos, heading, hp, engine }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attacker {
    pub pos: [f64; 3],
    pub heading: f64,
    pub hp: f64,
    pub engine: f64,
}

/// A possible target: `{ index, pos, hp, wheels, place, running, onLine }`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub index: usize,
    pub pos: [f64; 3],
    pub hp: f64,
    pub wheels: usize,
    pub place: u32,
    pub running: bool,
    pub on_line: bool,
}

/// Whether the attacker starts a ram now, and on whom (`pickTarget`); `roll` a random number in [0, 1) for this step.
pub fn pick_target(me: &Attacker, others: &[Target], aggression: &str, dt: f64, roll: f64) -> i64 {
    if me.hp < FIT_HP || me.engine < FIT_ENGINE {
        return -1;
    }
    let (mut best, mut best_score) = (-1i64, f64::NEG_INFINITY);
    for o in others {
        if !o.running || !o.on_line {
            continue;
        }
        let (dx, dz) = (o.pos[0] - me.pos[0], o.pos[2] - me.pos[2]);
        let d = dx.hypot(dz);
        if d > REACH_FT || d < 8.0 {
            continue;
        }
        if wrap_pi(dx.atan2(dz) - me.heading).abs() > CONE_RAD {
            continue;
        }
        // The weakest first (fewest wheels, fewest hit points), then the leader; nearer is better.
        let score = (4.0 - o.wheels as f64) * 2.0 + (1.0 - o.hp) * 3.0 + if o.place == 1 { 1.0 } else { 0.0 } - d / REACH_FT;
        if score > best_score {
            best_score = score;
            best = o.index as i64;
        }
    }
    if best < 0 {
        return -1;
    }
    if roll < chance(aggression) * dt {
        best
    } else {
        -1
    }
}

/// Where a ram is aimed (`ramPoint`): where the target will be, behind its middle.
pub fn ram_point(pos: &[f64; 3], target_pos: &[f64; 3], target_vel: &[f64; 3], target_heading: f64) -> [f64; 3] {
    let d = (target_pos[0] - pos[0]).hypot(target_pos[2] - pos[2]);
    let lead = (d / SPEED_FT_S).min(1.5);
    let back = if d > 30.0 { REAR_FT } else { 0.0 };
    [
        target_pos[0] + target_vel[0] * lead - target_heading.sin() * back,
        target_pos[1],
        target_pos[2] + target_vel[2] * lead - target_heading.cos() * back,
    ]
}

/// One step of a driver's ram (`ramStep`): starts one or keeps it while the target is ahead, within reach and the time
/// lasts. Returns the target's index, or -1 to race on.
pub fn ram_step(memory: &mut CombatDriver, me: &Attacker, others: &[Target], now: f64, dt: f64, roll: f64, aggression: &str) -> i64 {
    if memory.target >= 0 {
        let o = others.iter().find(|x| x.index as i64 == memory.target);
        let behind = o.is_some_and(|o| !o.on_line || wrap_pi((o.pos[0] - me.pos[0]).atan2(o.pos[2] - me.pos[2]) - me.heading).abs() > 1.75);
        let far = o.is_some_and(|o| (o.pos[0] - me.pos[0]).hypot(o.pos[2] - me.pos[2]) > REACH_FT * 1.3);
        if o.is_none_or(|o| !o.running) || behind || far || now > memory.until || me.hp < FIT_HP * 0.75 {
            memory.target = -1;
            memory.rest_until = now + REST_S;
        }
        return memory.target;
    }
    if now < memory.rest_until || now < START_S {
        return -1;
    }
    let target = pick_target(me, others, aggression, dt, roll);
    if target >= 0 {
        memory.target = target;
        memory.until = now + RAM_S;
    }
    target
}

/// Whether a computer truck should repair now (`wantsRepair`): `view` is its `combatTruckView`.
pub fn wants_repair(view: &Value) -> bool {
    let f = |k: &str| view.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let b = |k: &str| view.get(k).and_then(Value::as_bool).unwrap_or(false);
    if b("wrecked") || b("quit") || f("cost") <= 0.0 {
        return false;
    }
    let wheel_gone = view.get("wheels").and_then(Value::as_array).is_some_and(|w| w.iter().any(|x| x.as_f64().unwrap_or(0.0) < 0.0));
    if wheel_gone {
        return f("credits") >= REPAIR_WHEEL;
    }
    (f("hp") < REPAIR_AT_HP || f("engine") < REPAIR_AT_ENGINE) && f("credits") >= f("cost").min(400.0)
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/combat.test.mjs (the computer drivers' cases).
    use super::*;
    use serde_json::json;

    #[test]
    fn a_computer_truck_rams_a_truck_ahead_on_its_line() {
        let me = Attacker { pos: [0.0; 3], heading: 0.0, hp: 1.0, engine: 1.0 };
        let ahead = Target { index: 1, pos: [0.0, 0.0, 100.0], hp: 0.5, wheels: 3, place: 2, running: true, on_line: true };
        assert_eq!(pick_target(&me, &[ahead], "normal", 1.0, 0.0), 1);
        assert_eq!(pick_target(&me, &[Target { pos: [0.0, 0.0, -100.0], ..ahead }], "normal", 1.0, 0.0), -1, "behind");
        assert_eq!(pick_target(&me, &[Target { on_line: false, ..ahead }], "normal", 1.0, 0.0), -1, "off its line");
        assert_eq!(pick_target(&Attacker { hp: 0.2, ..me }, &[ahead], "normal", 1.0, 0.0), -1, "too hurt");
        assert_eq!(pick_target(&me, &[ahead], "normal", 1.0, 0.99), -1, "the dice");
        let weak = Target { index: 2, pos: [10.0, 0.0, 120.0], hp: 0.2, wheels: 2, ..ahead };
        assert_eq!(pick_target(&me, &[ahead, weak], "normal", 1.0, 0.0), 2);
        let mut memory = create_combat_driver();
        assert_eq!(ram_step(&mut memory, &me, &[ahead], START_S - 1.0, 1.0, 0.0, "normal"), -1, "off the grid");
        assert_eq!(ram_step(&mut memory, &me, &[ahead], START_S + 1.0, 1.0, 0.0, "normal"), 1);
        assert_eq!(ram_step(&mut memory, &me, &[ahead], START_S + 1.0 + RAM_S + 0.1, 1.0, 0.0, "normal"), -1, "time up");
        assert!(memory.rest_until > START_S + 1.0);
        let point = ram_point(&[0.0; 3], &[0.0, 0.0, 100.0], &[0.0, 0.0, 50.0], 0.0);
        assert!(point[2] > 100.0);
    }

    #[test]
    fn a_computer_truck_repairs_with_a_wheel_gone_or_badly_hurt() {
        let view = json!({ "wrecked": false, "quit": false, "cost": 900, "wheels": [1, 1, -1, 1], "hp": 0.8, "engine": 1, "credits": 600 });
        assert!(wants_repair(&view));
        let with = |k: &str, v: Value| {
            let mut x = view.clone();
            x[k] = v;
            x
        };
        assert!(!wants_repair(&with("credits", json!(100))));
        assert!(!wants_repair(&with("wheels", json!([1, 1, 1, 1]))));
        let mut hurt = with("wheels", json!([1, 1, 1, 1]));
        hurt["hp"] = json!(0.2);
        assert!(wants_repair(&hurt));
    }
}
