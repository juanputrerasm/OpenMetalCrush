//! Loose Wheels' rules ("Wheels damage" in Options), ported from OpenMTM2 `src/game/extensions/loose-wheels.js`
//! (docs/EXTENSIONS.md, "Mutator: Loose Wheels"), an OpenMTM2 addition: Combat's wheels in every race. It is a mutator,
//! not a mode: it rides on whatever race is run, and changes nothing but the wheels.
//!
//! - Wear: every wheel has Combat's pool (250 hit points). A hit, measured as Combat measures it (`impact_of`), wears
//!   the wheels at the struck corner by Combat's shares, each at most `WHEEL_CAP` of its pool in one hit; a roll at speed
//!   wears all four by Combat's roll cost. A wheel struck again once its pool is empty comes off.
//! - Hard hits: a hit of `POP_AT` or more takes the struck wheel off at once; one of `AXLE_AT` or more tears the struck
//!   end's axle away, both wheels with it (Combat's `wreck_shed`).
//! - A lost wheel is thrown as a loose object, and the truck limps on the bare axle end.
//! - Getting them back: `repair_s` seconds after the last wheel came off (the computer trucks always, at `repair_s` or,
//!   when the player's is off, at `CPU_REPAIR_S`); or the pit crew (the Crash Damage key, X): the truck is held still for
//!   as long (`pit_hold_s`; `PIT_S` when that is never), then restored, worn wheels and the body's dents too.
//! - The body: a hit that counts dents the struck corner's hull zones (`dents_of`).
//!
//! The runtime is `omc-sim`'s `extensions::loose_wheels_session`.

// The JS's comparisons are kept as written: `!(a > b)` is not `a <= b` with NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::combat::{wheel_at, wreck_shed, Impact, COMBAT_HP, IMPACT, SHARE_FRONT, SHARE_LANDING, SHARE_REAR, SHARE_SIDE, WHEEL_CAP};
use serde_json::{json, Value};

/// A wheel's pool.
pub const WHEEL: f64 = COMBAT_HP.wheel;
/// A hit this big takes the struck wheel off at once; this big, the struck end's axle.
pub const POP_AT: f64 = 150.0;
pub const AXLE_AT: f64 = 260.0;
/// The pit crew's hold and the computer trucks' wait when the player's auto-repair is off, seconds.
pub const PIT_S: f64 = 2.0;
pub const CPU_REPAIR_S: f64 = 8.0;
/// How long the pit crew holds a truck: as long as the wait for the wheels, `repair_s` (Options, "Wheels back on
/// after"), or `PIT_S` when they never come back by themselves (`looseWheelRules`).
pub fn pit_hold_s(repair_s: f64) -> f64 {
    if repair_s > 0.0 { repair_s } else { PIT_S }
}
/// The Auto-repair choices (Options, Game), seconds; 0 is never (the pit crew only).
pub const REPAIR_CHOICES: [u32; 4] = [5, 8, 12, 0];
pub const DEFAULT_REPAIR_S: f64 = 8.0;

/// The messages the race shows the player (`LOOSE_WHEEL_TEXT`).
pub const TEXT_OFF: &str = "Wheel off! X for the pit crew";
pub const TEXT_OFF_AUTO: &str = "Wheel off! X for the pit crew, or it is back on in <<1>> s";
pub const TEXT_AXLE: &str = "Axle gone! X for the pit crew";
pub const TEXT_PIT: &str = "Pit crew: wheels back on in <<1>> s";
pub const TEXT_BACK: &str = "Wheels back on";
pub const TEXT_NOTHING: &str = "Nothing to fix";

/// A truck's wheels: pools, which are off, which axles are gone, and its repair under way (`createWheelState`).
#[derive(Debug, Clone, PartialEq)]
pub struct WheelState {
    pub wheels: [f64; 4],
    pub lost: [bool; 4],
    pub axles: [bool; 2],
    pub down_since: Option<f64>,
    pub pit_until: Option<f64>,
    pub repairs: u32,
    pub pits: u32,
}

pub fn create_wheel_state(full: f64) -> WheelState {
    WheelState { wheels: [full; 4], lost: [false; 4], axles: [false; 2], down_since: None, pit_until: None, repairs: 0, pits: 0 }
}

/// Whether a truck has anything for the pit crew: a wheel off or worn (`needsRepair`).
pub fn needs_repair(t: &WheelState, full: f64) -> bool {
    t.lost.iter().any(|x| *x) || t.wheels.iter().any(|&w| w < full)
}

/// What a hit did: the wheels that came off, and the axle torn away (0 front, 1 rear) or -1.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelsOff {
    pub off: Vec<usize>,
    pub axle: i64,
}

/// A hit (`impact_of`, its amount already scaled for a hit between trucks) on a truck's wheels (`wheelHit`); `now`
/// starts the auto-repair's clock.
pub fn wheel_hit(t: &mut WheelState, impact: &Impact, now: f64, pit_s: f64) -> WheelsOff {
    let mut out = WheelsOff { off: Vec::new(), axle: -1 };
    let amount = impact.amount;
    if !(amount >= IMPACT.least) {
        return out;
    }
    let cap = WHEEL * WHEEL_CAP;
    fn knock(t: &mut WheelState, w: usize, out: &mut WheelsOff) {
        if !t.lost[w] {
            t.lost[w] = true;
            t.wheels[w] = 0.0;
            out.off.push(w);
        }
    }
    if impact.kind == "roll" {
        // A roll wears every wheel, never takes one off.
        for w in 0..4 {
            if !t.lost[w] {
                t.wheels[w] = (t.wheels[w] - amount.min(cap)).max(0.0);
            }
        }
    } else if amount >= AXLE_AT {
        // The struck end's axle (the other one when that is already gone), both its wheels with it.
        let before = t.lost;
        for w in wreck_shed(&mut t.lost, impact.end) {
            t.wheels[w] = 0.0;
            if !before[w] {
                out.off.push(w);
            }
        }
        if let Some(&first) = out.off.first() {
            out.axle = if first < 2 { 0 } else { 1 };
        }
        if out.axle >= 0 {
            t.axles[out.axle as usize] = true;
        }
    } else {
        let near = wheel_at(impact.end, impact.side);
        if amount >= POP_AT {
            knock(t, near, &mut out);
        }
        let wear = |t: &mut WheelState, w: usize, share: f64, out: &mut WheelsOff| {
            if t.lost[w] || !(share > 0.0) {
                return;
            }
            let before = t.wheels[w];
            t.wheels[w] = (before - (amount * share).min(cap)).max(0.0);
            if before <= 0.0 {
                knock(t, w, out);
            }
        };
        match impact.kind {
            "front" => {
                wear(t, near, SHARE_FRONT.1, &mut out);
                wear(t, near ^ 1, SHARE_FRONT.2, &mut out);
            }
            "rear" => {
                wear(t, near, SHARE_REAR.1, &mut out);
                wear(t, near ^ 1, SHARE_REAR.2, &mut out);
            }
            "side" => {
                wear(t, near, SHARE_SIDE.0, &mut out);
                wear(t, near ^ 2, SHARE_SIDE.1, &mut out);
            }
            "landing" => {
                // A landing wears all four; only a hard one (`POP_AT`) takes the low corner's wheel off.
                for w in 0..4 {
                    if !t.lost[w] {
                        t.wheels[w] = (t.wheels[w] - (amount * SHARE_LANDING.1).min(cap)).max(0.0);
                    }
                }
            }
            _ => {}
        }
    }
    // Every wheel lost starts the wait again, and the pit crew's hold when it is at work.
    if !out.off.is_empty() {
        t.down_since = Some(now);
        if t.pit_until.is_some() {
            t.pit_until = Some(now + pit_s);
        }
    }
    out
}

/// Everything back (`restoreWheels`): every wheel on with a full pool, every axle, no repair under way; `pit` when the
/// pit crew did it (the body's dents go too).
pub fn restore_wheels(t: &mut WheelState, full: f64, pit: bool) {
    t.wheels = [full; 4];
    t.lost = [false; 4];
    t.axles = [false; 2];
    t.down_since = None;
    t.pit_until = None;
    t.repairs += 1;
    if pit {
        t.pits += 1;
    }
}

/// A dent of the body: a hull zone (1 to 12), how many pushes, and the force for the game's levels (`dentsOf`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dent {
    pub zone: usize,
    pub steps: u32,
    pub force: f64,
}

/// The hull zones a hit at a corner dents (`dentsOf`): the points on the struck end and side, the outermost two; a
/// landing or a roll dents none.
pub fn dents_of(scrape_points: &[[f64; 3]], impact: &Impact) -> Vec<Dent> {
    if scrape_points.is_empty() || impact.kind == "landing" || impact.kind == "roll" || !(impact.amount >= IMPACT.least) {
        return Vec::new();
    }
    let side = if impact.side >= 0.0 { 1.0 } else { -1.0 };
    let end = if impact.end >= 0.0 { 1.0 } else { -1.0 };
    // `Math.sign`: 0 for 0, which matches neither side nor end.
    let sign = |x: f64| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 };
    let mut picked: Vec<(usize, [f64; 3])> = scrape_points.iter().enumerate().map(|(k, p)| (k + 1, *p)).filter(|(_, p)| sign(p[0]) == side && sign(p[2]) == end).collect();
    // A stable sort, as Array.prototype.sort is.
    picked.sort_by(|a, b| b.1[2].abs().total_cmp(&a.1[2].abs()));
    let force = impact.amount * 200.0;
    let steps = 4u32.min(1 + (impact.amount / 60.0).floor() as u32);
    picked.into_iter().take(2).map(|(zone, _)| Dent { zone, steps, force }).collect()
}

/// The pit crew called at `now` (`callPit`): held for `pit_s`; false with nothing to fix (`body`
/// says a part of a destructible truck's is off or hanging) or the crew already on it.
pub fn call_pit(t: &mut WheelState, now: f64, pit_s: f64, body: bool) -> bool {
    if t.pit_until.is_some() || !(body || needs_repair(t, WHEEL)) {
        return false;
    }
    t.pit_until = Some(now + pit_s);
    true
}

/// Whether a truck's repair is due at `now` (`repairDue`): the pit crew done, or its wait (`repair_s`, 0 never) over.
pub fn repair_due(t: &WheelState, now: f64, repair_s: f64) -> bool {
    if let Some(until) = t.pit_until {
        return now >= until;
    }
    repair_s > 0.0 && t.down_since.is_some_and(|d| now - d >= repair_s)
}

/// A truck's wheels for the drawing and the HUD, in Combat's shape (`wheelView`): a lost wheel's share is -1.
pub fn wheel_view(t: &WheelState, now: f64, repair_s: f64, full: f64) -> Value {
    let back = match (t.pit_until, t.down_since) {
        (None, Some(d)) if repair_s > 0.0 => json!((d + repair_s - now).max(0.0)),
        _ => Value::Null,
    };
    json!({
        "wheels": (0..4).map(|n| if t.lost[n] { -1.0 } else { t.wheels[n] / full }).collect::<Vec<_>>(), "axles": t.axles,
        "engine": 1, "wrecked": false,
        "pit": t.pit_until.map_or(Value::Null, |p| json!((p - now).max(0.0))),
        "back": back, "repairs": t.repairs, "pits": t.pits,
    })
}

/// The damage figure on the timing board and over the names, a whole percent (`damagePercent`): how much of its
/// weakest wheel's pool a truck has left. 0 only with a wheel off; a wheel worn to nothing but still on shows 1.
pub fn damage_percent(view: Option<&Value>) -> u32 {
    let Some(w) = view.and_then(|v| v.get("wheels")).and_then(Value::as_array).filter(|w| !w.is_empty()) else { return 100 };
    let shares: Vec<f64> = w.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
    if shares.iter().any(|&s| s < 0.0) {
        return 0;
    }
    let least = shares.iter().copied().fold(f64::INFINITY, f64::min);
    // `Math.round`: half up.
    ((least * 100.0 + 0.5).floor()).clamp(1.0, 100.0) as u32
}

/// The board's damage line (`damageText`): the percent, and with a wheel off the pit crew's or the wait's seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageText {
    pub percent: u32,
    pub extra: Option<f64>,
    pub pit: bool,
}

pub fn damage_text(view: Option<&Value>) -> DamageText {
    let p = damage_percent(view);
    let get = |k: &str| view.and_then(|v| v.get(k)).and_then(Value::as_f64);
    if let Some(pit) = get("pit") {
        return DamageText { percent: p, extra: Some(pit.ceil()), pit: true };
    }
    match get("back") {
        Some(back) if p == 0 => DamageText { percent: p, extra: Some(back.ceil()), pit: false },
        _ => DamageText { percent: p, extra: None, pit: false },
    }
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/loose-wheels.test.mjs (the rules' cases).
    use super::*;
    use crate::extensions::{extension_by_id, loose_wheels_for};
    use crate::settings::Settings;

    const FULL: f64 = WHEEL;
    // A front-left hit (end +1, side -1): the front left wheel (1) is near, the front right (0) far.
    fn front(amount: f64) -> Impact {
        Impact { kind: "front", amount, side: -1.0, end: 1.0 }
    }

    #[test]
    fn off_by_default_back_on_after_8_s() {
        let s = Settings::default();
        assert!(!s.loose_wheels);
        assert_eq!(s.loose_wheels_repair_s, 8);
        assert_eq!(DEFAULT_REPAIR_S, 8.0);
        assert_eq!(REPAIR_CHOICES, [5, 8, 12, 0]);
    }

    #[test]
    fn a_race_takes_loose_wheels_only_when_asked() {
        let on = Settings { loose_wheels: true, loose_wheels_repair_s: 12, ..Settings::default() };
        assert_eq!(loose_wheels_for(&on, None, "mtm2", false), Some(12.0));
        assert_eq!(loose_wheels_for(&Settings::default(), None, "mtm2", false), None);
        assert_eq!(loose_wheels_for(&on, None, "mtm1", false), None);
        assert_eq!(loose_wheels_for(&on, None, "evo2", false), None);
        assert_eq!(loose_wheels_for(&on, None, "mtm2", true), None);
        assert_eq!(loose_wheels_for(&on, extension_by_id("combat"), "mtm2", false), None, "Combat has its own wheels");
        assert_eq!(loose_wheels_for(&on, extension_by_id("hockey"), "mtm2", false), None);
        assert!(loose_wheels_for(&on, extension_by_id("race-rumble"), "mtm2", false).is_some(), "Race & Rumble asks for it");
        let never = Settings { loose_wheels_repair_s: 0, ..on.clone() };
        assert_eq!(loose_wheels_for(&never, None, "mtm2", false), Some(0.0));
        assert_eq!(loose_wheels_for(&Settings { crash_damage: false, ..on }, None, "mtm2", false), None, "only with Crash damage on");
    }

    #[test]
    fn wear_by_combats_shares() {
        let mut t = create_wheel_state(FULL);
        assert!(wheel_hit(&mut t, &front(IMPACT.least - 1.0), 0.0, PIT_S).off.is_empty());
        assert_eq!(t.wheels, [FULL; 4]);
        wheel_hit(&mut t, &front(100.0), 0.0, PIT_S);
        assert_eq!(t.wheels[1], FULL - 60.0, "near: 0.6");
        assert_eq!(t.wheels[0], FULL - 20.0, "far: 0.2");
        wheel_hit(&mut t, &front(140.0), 0.0, PIT_S);
        assert_eq!(t.wheels[1], FULL - 60.0 - FULL * WHEEL_CAP, "capped");
    }

    #[test]
    fn a_worn_out_wheel_struck_again_comes_off() {
        let mut t = create_wheel_state(FULL);
        t.wheels[1] = 0.0;
        assert_eq!(wheel_hit(&mut t, &front(50.0), 12.0, PIT_S).off, vec![1]);
        assert!(t.lost[1]);
        assert_eq!(t.down_since, Some(12.0));
        assert!(wheel_hit(&mut t, &front(50.0), 13.0, PIT_S).off.is_empty(), "already off");
        assert_eq!(t.down_since, Some(12.0));
    }

    #[test]
    fn a_violent_hit_pops_a_wheel_a_huge_one_an_axle() {
        let mut t = create_wheel_state(FULL);
        assert_eq!(wheel_hit(&mut t, &front(POP_AT), 0.0, PIT_S).off, vec![1]);
        let mut u = create_wheel_state(FULL);
        let mut out = wheel_hit(&mut u, &Impact { kind: "rear", amount: AXLE_AT, side: 1.0, end: -1.0 }, 0.0, PIT_S);
        out.off.sort();
        assert_eq!(out.off, vec![2, 3]);
        assert_eq!(out.axle, 1);
        assert_eq!(u.axles, [false, true]);
    }

    #[test]
    fn a_roll_wears_all_four_a_landing_only_off_when_hard() {
        let mut t = create_wheel_state(FULL);
        t.wheels = [0.0; 4];
        assert!(wheel_hit(&mut t, &Impact { kind: "roll", amount: 40.0, side: 1.0, end: 1.0 }, 0.0, PIT_S).off.is_empty());
        let mut u = create_wheel_state(FULL);
        wheel_hit(&mut u, &Impact { kind: "landing", amount: 100.0, side: 1.0, end: -1.0 }, 0.0, PIT_S);
        assert_eq!(u.wheels, [FULL - 10.0; 4]);
        assert_eq!(wheel_hit(&mut u, &Impact { kind: "landing", amount: POP_AT, side: 1.0, end: -1.0 }, 0.0, PIT_S).off, vec![2]);
    }

    #[test]
    fn the_pit_crew() {
        let mut t = create_wheel_state(FULL);
        assert!(!needs_repair(&t, FULL));
        assert!(!call_pit(&mut t, 5.0, PIT_S, false));
        wheel_hit(&mut t, &front(AXLE_AT), 5.0, PIT_S);
        assert!(call_pit(&mut t, 6.0, PIT_S, false));
        assert!(!call_pit(&mut t, 6.5, PIT_S, false), "already on it");
        assert!(!repair_due(&t, 7.9, 0.0));
        assert!(repair_due(&t, 8.0, 0.0));
        restore_wheels(&mut t, FULL, true);
        assert_eq!(t, WheelState { wheels: [FULL; 4], lost: [false; 4], axles: [false; 2], down_since: None, pit_until: None, repairs: 1, pits: 1 });
    }

    #[test]
    fn the_wait() {
        let mut t = create_wheel_state(FULL);
        wheel_hit(&mut t, &front(POP_AT), 10.0, PIT_S);
        assert!(!repair_due(&t, 17.9, 8.0));
        assert!(repair_due(&t, 18.0, 8.0));
        assert!(!repair_due(&t, 1000.0, 0.0));
        let v = wheel_view(&t, 15.0, 8.0, FULL);
        assert_eq!(v["wheels"][1], json!(-1.0));
        assert_eq!(v["back"], json!(3.0));
        assert_eq!(v["pit"], Value::Null);
    }

    #[test]
    fn the_boards_damage() {
        let mut t = create_wheel_state(FULL);
        assert_eq!(damage_percent(Some(&wheel_view(&t, 0.0, 8.0, FULL))), 100);
        wheel_hit(&mut t, &front(100.0), 0.0, PIT_S);
        assert_eq!(damage_percent(Some(&wheel_view(&t, 0.0, 8.0, FULL))), 76, "the front left: 250 - 60");
        t.wheels[1] = 0.0;
        assert_eq!(damage_percent(Some(&wheel_view(&t, 0.0, 8.0, FULL))), 1, "worn to nothing but still on");
        assert_eq!(t.down_since, None, "no wait while every wheel is on");
        wheel_hit(&mut t, &front(50.0), 10.0, PIT_S);
        assert_eq!(damage_text(Some(&wheel_view(&t, 12.5, 8.0, FULL))), DamageText { percent: 0, extra: Some(6.0), pit: false });
        call_pit(&mut t, 13.0, PIT_S, false);
        assert_eq!(damage_text(Some(&wheel_view(&t, 13.5, 8.0, FULL))), DamageText { percent: 0, extra: Some(2.0), pit: true });
    }

    #[test]
    fn another_wheel_lost_while_waiting_starts_the_wait_again() {
        let mut t = create_wheel_state(FULL);
        wheel_hit(&mut t, &front(POP_AT), 0.0, PIT_S);
        assert!(!repair_due(&t, 7.0, 8.0));
        wheel_hit(&mut t, &Impact { kind: "rear", amount: POP_AT, side: 1.0, end: -1.0 }, 7.0, PIT_S);
        assert!(!repair_due(&t, 8.5, 8.0), "not 1 s after the second wheel");
        assert!(repair_due(&t, 15.0, 8.0));
        let mut u = create_wheel_state(FULL);
        wheel_hit(&mut u, &front(POP_AT), 0.0, PIT_S);
        call_pit(&mut u, 1.0, PIT_S, false);
        wheel_hit(&mut u, &Impact { kind: "rear", amount: POP_AT, side: 1.0, end: -1.0 }, 2.5, PIT_S);
        assert!(!repair_due(&u, 3.1, 0.0));
        assert!(repair_due(&u, 4.5, 0.0));
    }

    #[test]
    fn a_counted_hit_dents_the_struck_corners_outermost_zones() {
        let hull = [
            [-3.67, 0.0, 9.2], [3.67, 0.0, 9.2], [-3.67, 2.56, 9.2], [3.67, 2.56, 9.2], [-2.61, 5.23, 1.89], [2.61, 5.23, 1.89],
            [-2.14, 5.23, -0.8], [2.1, 5.23, -0.8], [-3.67, 2.82, -9.2], [3.67, 2.82, -9.2], [-3.67, 0.0, -9.2], [3.67, 0.0, -9.2],
        ];
        let zones = |i: &Impact| {
            let mut z: Vec<usize> = dents_of(&hull, i).iter().map(|d| d.zone).collect();
            z.sort();
            z
        };
        assert_eq!(zones(&front(100.0)), vec![1, 3], "front left");
        assert_eq!(zones(&Impact { kind: "rear", amount: 100.0, side: 1.0, end: -1.0 }), vec![10, 12]);
        assert_eq!(dents_of(&hull, &front(100.0))[0].force, 20000.0);
        assert!(dents_of(&hull, &Impact { kind: "landing", amount: 200.0, side: 1.0, end: 1.0 }).is_empty());
        assert!(dents_of(&hull, &front(5.0)).is_empty());
    }
}
