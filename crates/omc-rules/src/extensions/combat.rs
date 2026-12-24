//! Combat's rules, ported from OpenMTM2 `src/game/extensions/combat.js` (docs/EXTENSIONS.md), an addition, not in the
//! game: a circuit or rally race where the trucks wreck each other, after Carmageddon's combat racing but with no
//! power-ups. The race is the track's own (its checkpoints, laps and ending).
//!
//! - **Hit points.** Each truck has a pool for the whole truck (`global`), one for the engine, one for the gearbox and
//!   one for each wheel (FR, FL, RR, RL). Every hit takes from the whole truck and shares some out by where it came
//!   from: a head-on mostly hurts the engine, a hit from the side the wheels on that side. The gearbox is under the
//!   truck, out of the way, until a wheel is gone (`GEARBOX_EXPOSED`); a worn one misses gears.
//! - **Never out for a part.** A dead engine or gearbox does not end the race: the truck crawls (`CRAWL`).
//! - **Wheels come off last.** A wheel takes at most `WHEEL_CAP` of its pool in one hit, and comes off only once its pool
//!   is empty, the truck has lost half its hit points or more, and that corner is hit again.
//! - **Out.** A truck is wrecked when its hit points run out, or when its last wheel comes off and it has not the
//!   credits to put one back. A wreck tears off the struck end's axle (`wreck_shed`). A wrecked player watches on.
//! - **Credits** for each checkpoint and lap, for each hit point taken off another truck and for each wreck; the Crash
//!   Damage key (X) spends them on repairs.
//! - **The winner** is the first truck home, or the last truck still running.
//!
//! Impacts are measured by how much a truck's velocity changes in a step, beyond gravity (`impact_of`). The runtime is
//! `omc-sim`'s `extensions::combat_core` and `combat_session`; Deathmatch fights with the same damage.

// The JS's comparisons are kept as written: `!(a > b)` is not `a <= b` with NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::net_wire::{from_vehicles, local_index, vehicle_index};
use openphotex_sim::mtm2::gear;
use serde_json::{json, Map, Value};

pub const DEFAULT_COMBAT_LAPS: u32 = 3;

/// The pools at a toughness (`COMBAT_HP` at Normal).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pools {
    pub global: f64,
    pub engine: f64,
    pub gearbox: f64,
    pub wheel: f64,
}

/// The pools at Normal toughness.
pub const COMBAT_HP: Pools = Pools { global: 1000.0, engine: 300.0, gearbox: 300.0, wheel: 250.0 };

/// Toughness: every pool times this (`TOUGHNESS`); `None` for a name that is not one.
pub fn toughness(name: &str) -> Option<f64> {
    match name {
        "soft" => Some(0.7),
        "normal" => Some(1.0),
        "tough" => Some(1.5),
        _ => None,
    }
}

/// What a truck out of the fight is called under its name: wrecked, or left.
pub const WRECKED_LABEL: &str = "Wrecked";
pub const OUT_LABEL: &str = "Out";
/// Wheel order, as the simulation's tires: front right, front left, rear right, rear left.
pub const WHEEL_NAMES: [&str; 4] = ["front right", "front left", "rear right", "rear left"];

/// The impact figures (`IMPACT`): see combat.js.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImpactFigures {
    pub step_ft_s: f64,
    pub per_ft_s: f64,
    pub least: f64,
    pub cap: f64,
    pub alone: f64,
    pub alone_free_ft_s: f64,
    pub landing: f64,
    pub landing_free_ft_s: f64,
    pub truck_free_ft_s: f64,
    pub truck_full_ft_s: f64,
}

pub const IMPACT: ImpactFigures = ImpactFigures {
    step_ft_s: 4.0,
    per_ft_s: 4.5,
    least: 12.0,
    cap: 0.2,
    alone: 0.35,
    alone_free_ft_s: 30.0,
    landing: 1.5,
    landing_free_ft_s: 45.0,
    truck_free_ft_s: 15.0,
    truck_full_ft_s: 40.0,
};

/// The share of a hit between trucks that counts, by their closing speed (ft/s) (`truckShare`).
pub fn truck_share(closing_ft_s: f64) -> f64 {
    ((closing_ft_s - IMPACT.truck_free_ft_s) / (IMPACT.truck_full_ft_s - IMPACT.truck_free_ft_s)).clamp(0.0, 1.0)
}

/// How fast two trucks closed on each other (ft/s): each one's speed toward the other (`closingSpeed`).
pub fn closing_speed(close_a: f64, close_b: f64) -> f64 {
    (close_a + close_b).max(0.0)
}

/// Two trucks in one fight (`ENGAGE`): the first blow counts in full, later ones only for `full_s` after the first
/// contact, then less, down to nothing at `gone_s`; a new contact after `rehit_gap_s` apart, closing fast, is a new blow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Engage {
    pub full_s: f64,
    pub gone_s: f64,
    pub apart_s: f64,
    pub rehit_gap_s: f64,
}

pub const ENGAGE: Engage = Engage { full_s: 0.5, gone_s: 1.5, apart_s: 0.75, rehit_gap_s: 0.2 };

/// The share of a hit between trucks that counts, `held_s` seconds into their fight (`engageShare`).
pub fn engage_share(held_s: f64) -> f64 {
    ((ENGAGE.gone_s - held_s) / (ENGAGE.gone_s - ENGAGE.full_s)).clamp(0.0, 1.0)
}

/// A truck flipped over at speed (`ROLL`).
pub const ROLL_FREE_FT_S: f64 = 30.0;
pub const ROLL_PER_FT_S: f64 = 0.8;
pub const ROLL_MOST: f64 = 50.0;

/// What a flip at `speed_ft_s` costs (`rollCost`).
pub fn roll_cost(speed_ft_s: f64) -> f64 {
    ROLL_MOST.min((speed_ft_s - ROLL_FREE_FT_S).max(0.0) * ROLL_PER_FT_S)
}

/// The share of a hit each part takes, by where it came from (`SHARES`): `(engine or gearbox, near, far)`.
pub const SHARE_FRONT: (f64, f64, f64) = (0.6, 0.6, 0.2);
pub const SHARE_REAR: (f64, f64, f64) = (0.2, 0.6, 0.2);
pub const SHARE_SIDE: (f64, f64) = (0.8, 0.4);
/// A landing: the gearbox's share and each wheel's.
pub const SHARE_LANDING: (f64, f64) = (0.15, 0.1);
/// With a wheel gone every hit takes this share of its amount from the gearbox too.
pub const GEARBOX_EXPOSED: f64 = 0.35;
/// A wheel loses at most this share of its pool in one hit; it comes off only with the truck at or under `WHEEL_OFF_AT`.
pub const WHEEL_CAP: f64 = 0.3;
pub const WHEEL_OFF_AT: f64 = 0.5;
/// A truck that rams another (its closing speed this much over the other's) takes this share of the damage.
pub const RAMMER_EDGE: f64 = 1.3;
pub const RAMMER_SHARE: f64 = 0.25;
/// A truck touched another this recently (seconds): the hit is theirs.
pub const TOUCH_MEMORY_S: f64 = 0.25;
/// A hurt engine still gives this share of its power; the gearbox under this share misses gears, out for `MISS_S`.
pub const ENGINE_FLOOR: f64 = 0.4;
pub const GEARBOX_MISS: f64 = 0.5;
pub const MISS_S: f64 = 0.5;
/// A dead engine or gearbox: the truck crawls, at most `CRAWL_THROTTLE`, held under `CRAWL_TOP_FT_S` (about 8 mph).
pub const CRAWL_THROTTLE: f64 = 0.2;
pub const CRAWL_TOP_FT_S: f64 = 12.0;
/// The most an upshift misses, with the gearbox at no hit points.
pub const MISS_MOST: f64 = 0.6;

/// What earns credits: per checkpoint, per lap, per hit point dealt, per wreck (`CREDITS`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rewards {
    pub checkpoint: f64,
    pub lap: f64,
    pub per_hp: f64,
    pub wreck: f64,
}

pub const CREDITS: Rewards = Rewards { checkpoint: 50.0, lap: 200.0, per_hp: 1.0, wreck: 1000.0 };

/// A repair (`REPAIR`): per wheel put back on (it comes back with `REPAIR_WHEEL_BACK` of its pool), per hit point given
/// back; repairs at least `REPAIR_COOL_S` apart.
pub const REPAIR_WHEEL: f64 = 200.0;
pub const REPAIR_WHEEL_BACK: f64 = 0.3;
pub const REPAIR_PER_HP: f64 = 2.0;
pub const REPAIR_COOL_S: f64 = 3.0;
/// A stub dragging on the ground slows its truck by this (ft/s per second).
pub const STUB_DRAG_FT_S2: f64 = 5.0;
/// Events kept for the HUD.
pub const LOG_SIZE: usize = 16;

/// The pools' full values at a toughness (`combatPools`).
pub fn combat_pools(name: &str) -> Pools {
    let k = toughness(name).unwrap_or(1.0);
    Pools { global: COMBAT_HP.global * k, engine: COMBAT_HP.engine * k, gearbox: COMBAT_HP.gearbox * k, wheel: COMBAT_HP.wheel * k }
}

/// One truck's state.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatTruck {
    pub global: f64,
    pub engine: f64,
    pub gearbox: f64,
    pub wheels: [f64; 4],
    pub lost: [bool; 4],
    pub wrecked: bool,
    pub quit: bool,
    pub credits: f64,
    pub dealt: f64,
    pub wrecks: u32,
    pub repaired_at: f64,
    pub repairs: u32,
}

fn fresh_truck(full: &Pools, credits: f64) -> CombatTruck {
    CombatTruck {
        global: full.global,
        engine: full.engine,
        gearbox: full.gearbox,
        wheels: [full.wheel; 4],
        lost: [false; 4],
        wrecked: false,
        quit: false,
        credits,
        dealt: 0.0,
        wrecks: 0,
        repaired_at: f64::NEG_INFINITY,
        repairs: 0,
    }
}

/// An event of the log: `kind` "wheel", "wreck", "repair", "quit" or "revive".
#[derive(Debug, Clone, PartialEq)]
pub struct CombatEvent {
    pub id: u64,
    pub kind: &'static str,
    pub truck: usize,
    pub by: Option<i64>,
    pub wheel: Option<usize>,
    pub spent: Option<f64>,
    pub wheels_back: Option<Vec<usize>>,
}

impl CombatEvent {
    /// A new event, numbered by `say`.
    pub fn new(kind: &'static str, truck: usize) -> CombatEvent {
        CombatEvent { id: 0, kind, truck, by: None, wheel: None, spent: None, wheels_back: None }
    }

    /// The event as the view carries it.
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        m.insert("kind".into(), json!(self.kind));
        m.insert("truck".into(), json!(self.truck));
        if let Some(by) = self.by {
            m.insert("by".into(), json!(by));
        }
        if let Some(w) = self.wheel {
            m.insert("wheel".into(), json!(w));
        }
        if let Some(s) = self.spent {
            m.insert("spent".into(), json!(s));
        }
        if let Some(w) = &self.wheels_back {
            m.insert("wheelsBack".into(), json!(w));
        }
        Value::Object(m)
    }
}

/// A Combat's state (`createCombat`).
#[derive(Debug, Clone, PartialEq)]
pub struct Combat {
    pub full: Pools,
    pub credits: bool,
    pub start: f64,
    pub rewards: Rewards,
    pub trucks: Vec<CombatTruck>,
    /// Wrecked trucks in order.
    pub order: Vec<usize>,
    /// The recent events, the last `LOG_SIZE`, and the count so far (the last one's id).
    pub log: Vec<CombatEvent>,
    pub events: u64,
}

/// The options of `create_combat`: toughness, credits, credits at the start, and what earns credits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatOptions<'a> {
    pub toughness: &'a str,
    pub credits: bool,
    pub start_credits: f64,
    pub rewards: Rewards,
}

impl Default for CombatOptions<'_> {
    fn default() -> Self {
        CombatOptions { toughness: "normal", credits: true, start_credits: 500.0, rewards: CREDITS }
    }
}

/// `Math.max(0, Number(x) || 0)`.
fn non_negative(x: f64) -> f64 {
    if x.is_nan() {
        0.0
    } else {
        x.max(0.0)
    }
}

/// A Combat's state for `count` trucks (`createCombat`).
pub fn create_combat(count: usize, o: CombatOptions<'_>) -> Combat {
    let full = combat_pools(o.toughness);
    let start = if o.credits { non_negative(o.start_credits) } else { 0.0 };
    Combat { full, credits: o.credits, start, rewards: o.rewards, trucks: (0..count).map(|_| fresh_truck(&full, start)).collect(), order: Vec::new(), log: Vec::new(), events: 0 }
}

/// Another machine's rules (an online room's owner's): its toughness, every pool kept at the same share of its new
/// size, its credits switch, and its credits at the start for trucks that have not spent or earned any (`adoptRules`).
pub fn adopt_rules(c: &mut Combat, toughness: &str, credits: bool, start_credits: f64) {
    let (full, old) = (combat_pools(toughness), c.full);
    let start = non_negative(start_credits);
    for t in c.trucks.iter_mut() {
        t.global *= full.global / old.global;
        t.engine *= full.engine / old.engine;
        t.gearbox *= full.gearbox / old.gearbox;
        for w in t.wheels.iter_mut() {
            *w *= full.wheel / old.wheel;
        }
        if !credits {
            t.credits = 0.0;
        } else if !c.credits || (t.credits == c.start && t.repairs == 0 && t.dealt == 0.0) {
            t.credits = start;
        }
    }
    c.full = full;
    c.credits = credits;
    c.start = if credits { start } else { 0.0 };
}

/// An event into the log (`say`).
pub fn say(c: &mut Combat, mut event: CombatEvent) {
    c.events += 1;
    event.id = c.events;
    c.log.push(event);
    if c.log.len() > LOG_SIZE {
        c.log.remove(0);
    }
}

/// A truck's wheels still on (`wheelsOn`).
pub fn wheels_on(t: &CombatTruck) -> usize {
    t.lost.iter().filter(|x| !**x).count()
}

/// Whether a truck is still running (`running`).
pub fn running(t: &CombatTruck) -> bool {
    !t.wrecked && !t.quit
}

/// No wheels left and no credits to put one back on: the truck is done (`stranded`).
pub fn stranded(c: &Combat, t: &CombatTruck) -> bool {
    wheels_on(t) == 0 && (!c.credits || t.credits < REPAIR_WHEEL)
}

/// Where a hit came from and how hard it was (`impactOf`'s result): `side` +1 right or -1 left, `end` +1 front or -1
/// rear; `kind` "front", "rear", "side", "landing" or "roll".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    pub kind: &'static str,
    pub amount: f64,
    pub side: f64,
    pub end: f64,
}

/// Where a hit came from and how hard it was (`impactOf`): `dv` the change of velocity over the hit in body axes (x
/// right, y up, z forward), `excess` the change past `IMPACT.step_ft_s` summed step by step, `toward` where the other
/// truck was (body axes) when there was one.
pub fn impact_of(dv: [f64; 3], excess: f64, toward: Option<[f64; 3]>) -> Impact {
    let [x, y, z] = dv;
    let (kind, side, end);
    if let Some([tx, _, tz]) = toward {
        kind = if tz.abs() >= tx.abs() {
            if tz > 0.0 {
                "front"
            } else {
                "rear"
            }
        } else {
            "side"
        };
        side = if tx >= 0.0 { 1.0 } else { -1.0 };
        end = if tz >= 0.0 { 1.0 } else { -1.0 };
    } else if y > 0.0 && y >= x.hypot(z) {
        kind = "landing";
        side = if x >= 0.0 { -1.0 } else { 1.0 };
        end = if z >= 0.0 { -1.0 } else { 1.0 };
    } else if z.abs() >= x.abs() {
        // Pushed back: struck in front; pushed forward: struck from behind. The corner is on the side it was pushed from.
        kind = if z < 0.0 { "front" } else { "rear" };
        end = if z < 0.0 { 1.0 } else { -1.0 };
        side = if x > 0.0 { -1.0 } else { 1.0 };
    } else {
        kind = "side";
        side = if x > 0.0 { -1.0 } else { 1.0 };
        end = if z > 0.0 { -1.0 } else { 1.0 };
    }
    let size = (x * x + y * y + z * z).sqrt();
    let amount = if toward.is_some() {
        excess.max(0.0) * IMPACT.per_ft_s
    } else if kind == "landing" {
        (size - IMPACT.landing_free_ft_s).max(0.0) * IMPACT.per_ft_s * IMPACT.landing
    } else {
        (size - IMPACT.alone_free_ft_s).max(0.0) * IMPACT.per_ft_s * IMPACT.alone
    };
    Impact { kind, amount, side, end }
}

/// The wheel at a corner: `end` +1 front, `side` +1 right (`wheelAt`).
pub fn wheel_at(end: f64, side: f64) -> usize {
    (if end > 0.0 { 0 } else { 2 }) + (if side > 0.0 { 0 } else { 1 })
}

/// What a hit did (`applyHit`'s result): `taken` off the whole truck, the wheels that came off, whether it wrecked.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HitResult {
    pub taken: f64,
    pub wheels_off: Vec<usize>,
    pub wrecked: bool,
}

/// Apply a hit to truck `i` (`applyHit`). A wrecked truck takes nothing.
pub fn apply_hit(c: &mut Combat, i: usize, impact: &Impact) -> HitResult {
    let full = c.full;
    let credits_on = c.credits;
    let t = &mut c.trucks[i];
    let mut out = HitResult::default();
    if !running(t) || !(impact.amount > 0.0) {
        return out;
    }
    let amount = impact.amount.min(t.global).min(full.global * IMPACT.cap);
    t.global -= amount;
    out.taken = amount;
    if amount >= IMPACT.least {
        let near = wheel_at(impact.end, impact.side);
        let wheel = |t: &mut CombatTruck, w: usize, share: f64, out: &mut HitResult| {
            if t.lost[w] {
                return;
            }
            let before = t.wheels[w];
            t.wheels[w] = (before - (amount * share).min(full.wheel * WHEEL_CAP)).max(0.0);
            // Off: its pool was already empty, the truck is half gone, and this corner is struck.
            if before <= 0.0 && t.global <= full.global * WHEEL_OFF_AT {
                t.lost[w] = true;
                out.wheels_off.push(w);
            }
        };
        match impact.kind {
            "front" => {
                t.engine = (t.engine - amount * SHARE_FRONT.0).max(0.0);
                wheel(t, near, SHARE_FRONT.1, &mut out);
                wheel(t, near ^ 1, SHARE_FRONT.2, &mut out);
            }
            "rear" => {
                t.gearbox = (t.gearbox - amount * SHARE_REAR.0).max(0.0);
                wheel(t, near, SHARE_REAR.1, &mut out);
                wheel(t, near ^ 1, SHARE_REAR.2, &mut out);
            }
            "side" => {
                wheel(t, near, SHARE_SIDE.0, &mut out);
                wheel(t, near ^ 2, SHARE_SIDE.1, &mut out);
            }
            // A roll scuffs the body: only the whole truck.
            "roll" => {}
            _ => {
                t.gearbox = (t.gearbox - amount * SHARE_LANDING.0).max(0.0);
                // A landing never takes a wheel off: it only wears them.
                for w in 0..4 {
                    if !t.lost[w] {
                        t.wheels[w] = (t.wheels[w] - (amount * SHARE_LANDING.1).min(full.wheel * WHEEL_CAP)).max(0.0);
                    }
                }
            }
        }
    }
    // A wheel gone bares the gearbox (this hit's own wheel included).
    if amount >= IMPACT.least && impact.kind != "roll" && wheels_on(t) < 4 {
        t.gearbox = (t.gearbox - amount * GEARBOX_EXPOSED).max(0.0);
    }
    let stranded = wheels_on(t) == 0 && (!credits_on || t.credits < REPAIR_WHEEL);
    if t.global <= 0.0 || stranded {
        t.global = t.global.max(0.0);
        t.wrecked = true;
        out.wrecked = true;
        // A wreck tears off the struck end's axle: its wheels still on fly off with it.
        out.wheels_off.extend(wreck_shed(&mut t.lost, impact.end));
    }
    out
}

/// The wheels a wreck tears off (`wreckShed`): the struck end's axle comes away with whichever of its two wheels are
/// still on; when that axle has none left, the other one goes. They are marked lost. `end` +1 the front, -1 the rear.
pub fn wreck_shed(lost: &mut [bool; 4], end: f64) -> Vec<usize> {
    let first = if end > 0.0 { 0 } else { 1 };
    for axle in [first, 1 - first] {
        let on: Vec<usize> = [axle * 2, axle * 2 + 1].into_iter().filter(|&w| !lost[w]).collect();
        if on.is_empty() {
            continue;
        }
        for &w in &on {
            lost[w] = true;
        }
        return on;
    }
    Vec::new()
}

/// Which axles a truck has lost, front then rear (`axlesLost`): a wrecked truck's axle with both wheels gone. `view`
/// is the truck's `combatTruckView` (a lost wheel's share is -1).
pub fn axles_lost(view: Option<&Value>) -> [bool; 2] {
    let Some(v) = view else { return [false; 2] };
    let wrecked = v.get("wrecked").and_then(Value::as_bool).unwrap_or(false);
    let w = |k: usize| v.get("wheels").and_then(|a| a.get(k)).and_then(Value::as_f64).is_some_and(|x| x < 0.0);
    [0, 1].map(|k| wrecked && w(k * 2) && w(k * 2 + 1))
}

/// Who rammed whom (`ramShares`): each truck's share of its own damage, and whether the other is credited with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RamShares {
    pub a: f64,
    pub b: f64,
    pub credit_a: bool,
    pub credit_b: bool,
}

/// Who rammed whom when two trucks met: each truck's closing speed toward the other (`ramShares`).
pub fn ram_shares(close_a: f64, close_b: f64) -> RamShares {
    let (a, b) = (close_a.max(0.0), close_b.max(0.0));
    if a > b * RAMMER_EDGE && a > 5.0 {
        return RamShares { a: RAMMER_SHARE, b: 1.0, credit_a: true, credit_b: false };
    }
    if b > a * RAMMER_EDGE && b > 5.0 {
        return RamShares { a: 1.0, b: RAMMER_SHARE, credit_a: false, credit_b: true };
    }
    RamShares { a: 1.0, b: 1.0, credit_a: true, credit_b: true }
}

/// Credit truck `by` for `hp` taken off another truck, and for a wreck (`creditDamage`).
pub fn credit_damage(c: &mut Combat, by: i64, hp: f64, wrecked: bool) {
    if by < 0 || by as usize >= c.trucks.len() {
        return;
    }
    let (rewards, on) = (c.rewards, c.credits);
    let t = &mut c.trucks[by as usize];
    t.dealt += hp;
    if on {
        t.credits += (hp * rewards.per_hp).round();
    }
    if wrecked {
        t.wrecks += 1;
        if on {
            t.credits += rewards.wreck;
        }
    }
}

/// Credit truck `i` for checkpoints and laps it has just made (`creditProgress`).
pub fn credit_progress(c: &mut Combat, i: usize, checkpoints: f64, laps: f64) {
    if !c.credits {
        return;
    }
    let r = c.rewards;
    c.trucks[i].credits += checkpoints.max(0.0) * r.checkpoint + laps.max(0.0) * r.lap;
}

/// Mark truck `i` wrecked (its event and its place in the wreck order); `by` the truck that did it, or -1 (`wreck`).
pub fn wreck(c: &mut Combat, i: usize, by: i64) {
    c.trucks[i].wrecked = true;
    if !c.order.contains(&i) {
        c.order.push(i);
    }
    say(c, CombatEvent { by: Some(by), ..CombatEvent::new("wreck", i) });
}

/// Truck `i` back in the fight, whole (Deathmatch's respawn, `revive`): credits, damage dealt, wrecks and repairs kept;
/// its place in the wreck order cleared.
pub fn revive(c: &mut Combat, i: usize) {
    let full = c.full;
    let t = &mut c.trucks[i];
    t.global = full.global;
    t.engine = full.engine;
    t.gearbox = full.gearbox;
    t.wheels = [full.wheel; 4];
    t.lost = [false; 4];
    t.wrecked = false;
    t.repaired_at = f64::NEG_INFINITY;
    c.order.retain(|&j| j != i);
    say(c, CombatEvent::new("revive", i));
}

/// A truck leaves the fight of its own will (the player's Quit to watch): it counts as wrecked (`quit`).
pub fn quit(c: &mut Combat, i: usize) -> bool {
    if !running(&c.trucks[i]) {
        return false;
    }
    c.trucks[i].quit = true;
    if !c.order.contains(&i) {
        c.order.push(i);
    }
    say(c, CombatEvent::new("quit", i));
    true
}

/// What a full repair of truck `i` would cost (`repairCost`).
pub fn repair_cost(c: &Combat, i: usize) -> f64 {
    let (t, full) = (&c.trucks[i], &c.full);
    let wheels: f64 = (0..4).map(|n| full.wheel - if t.lost[n] { full.wheel * REPAIR_WHEEL_BACK } else { t.wheels[n] }).sum();
    let missing = full.global - t.global + full.engine - t.engine + full.gearbox - t.gearbox + wheels;
    t.lost.iter().filter(|x| **x).count() as f64 * REPAIR_WHEEL + (missing * REPAIR_PER_HP).ceil()
}

/// A repair done: what it cost and the wheels put back on.
#[derive(Debug, Clone, PartialEq)]
pub struct Repaired {
    pub spent: f64,
    pub wheels_back: Vec<usize>,
}

/// The repair key (`repair`): as much as the credits buy. A lost wheel is put back first; what is left is spread evenly
/// over the damage. `Err` says why it did nothing: "wrecked", "cooling", "whole", "credits".
/// `body` says a part of the truck's body is off (a destructible truck's, omc-sim truck_parts.rs): a truck whole but for
/// that is repaired for nothing.
pub fn repair(c: &mut Combat, i: usize, now: f64, body: bool) -> Result<Repaired, &'static str> {
    if !running(&c.trucks[i]) {
        return Err("wrecked");
    }
    if now - c.trucks[i].repaired_at < REPAIR_COOL_S {
        return Err("cooling");
    }
    if repair_cost(c, i) <= 0.0 {
        if !body {
            return Err("whole");
        }
        c.trucks[i].repaired_at = now;
        c.trucks[i].repairs += 1;
        say(c, CombatEvent { spent: Some(0.0), wheels_back: Some(Vec::new()), ..CombatEvent::new("repair", i) });
        return Ok(Repaired { spent: 0.0, wheels_back: Vec::new() });
    }
    let full = c.full;
    let t = &mut c.trucks[i];
    let (mut left, mut spent) = (t.credits, 0.0);
    let mut wheels_back = Vec::new();
    for w in 0..4 {
        if !t.lost[w] || left < REPAIR_WHEEL {
            continue;
        }
        t.lost[w] = false;
        t.wheels[w] = full.wheel * REPAIR_WHEEL_BACK;
        left -= REPAIR_WHEEL;
        spent += REPAIR_WHEEL;
        wheels_back.push(w);
    }
    // The same share of every pool's damage, as far as the credits go.
    let on: Vec<usize> = (0..4).filter(|&w| !t.lost[w]).collect();
    let missing = full.global - t.global + full.engine - t.engine + full.gearbox - t.gearbox + on.iter().map(|&w| full.wheel - t.wheels[w]).sum::<f64>();
    let buys = (left / REPAIR_PER_HP).floor();
    if missing > 0.0 && buys > 0.0 {
        let share = (buys / missing).min(1.0);
        let mend = |now: f64, max: f64| now + (max - now) * share;
        t.global = mend(t.global, full.global);
        t.engine = mend(t.engine, full.engine);
        t.gearbox = mend(t.gearbox, full.gearbox);
        for &w in &on {
            t.wheels[w] = mend(t.wheels[w], full.wheel);
        }
        let cost = (buys.min(missing) * REPAIR_PER_HP).ceil();
        spent += cost;
    }
    if spent <= 0.0 {
        return Err("credits");
    }
    t.credits -= spent;
    t.repaired_at = now;
    t.repairs += 1;
    say(c, CombatEvent { spent: Some(spent), wheels_back: Some(wheels_back.clone()), ..CombatEvent::new("repair", i) });
    Ok(Repaired { spent, wheels_back })
}

/// The engine's share of its power: `ENGINE_FLOOR` on its last hit point, `CRAWL_THROTTLE` at none (`enginePower`).
pub fn engine_power(c: &Combat, i: usize) -> f64 {
    let e = c.trucks[i].engine;
    if e <= 0.0 {
        CRAWL_THROTTLE
    } else {
        ENGINE_FLOOR + (1.0 - ENGINE_FLOOR) * (e / c.full.engine)
    }
}

/// Whether truck `i` only crawls: its engine or its gearbox dead (`crawling`).
pub fn crawling(c: &Combat, i: usize) -> bool {
    c.trucks[i].engine <= 0.0 || c.trucks[i].gearbox <= 0.0
}

/// The gearbox's share of its hit points (`gearboxHealth`).
pub fn gearbox_health(c: &Combat, i: usize) -> f64 {
    c.trucks[i].gearbox / c.full.gearbox
}

/// The gearbox's memory (`{ last, missUntil, target }`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GearMemory {
    pub last: i32,
    pub miss_until: f64,
    pub target: Option<i32>,
}

impl Default for GearMemory {
    fn default() -> Self {
        GearMemory { last: gear::FIRST, miss_until: 0.0, target: None }
    }
}

/// The gearbox's step on truck `i`'s gear (`gearboxStep`), with its memory, the clock `now` and a random number in
/// [0, 1). At no hit points it is stuck in first; under `GEARBOX_MISS` an upshift may miss, out of gear for `MISS_S`.
pub fn gearbox_step(c: &Combat, i: usize, controls_gear: &mut i32, memory: &mut GearMemory, now: f64, roll: f64) {
    let health = gearbox_health(c, i);
    if memory.miss_until > now {
        *controls_gear = gear::NEUTRAL;
        return;
    }
    if let Some(target) = memory.target.take() {
        // The missed gear goes in at last; it is not another shift.
        *controls_gear = target;
        memory.last = target;
    }
    if health <= 0.0 && *controls_gear > gear::FIRST {
        *controls_gear = gear::FIRST;
    }
    let up = memory.last >= gear::FIRST && *controls_gear > memory.last;
    if up && health < GEARBOX_MISS && roll < MISS_MOST * (GEARBOX_MISS - health) / GEARBOX_MISS {
        memory.target = Some(*controls_gear);
        memory.miss_until = now + MISS_S;
        *controls_gear = gear::NEUTRAL;
    }
    if *controls_gear != gear::NEUTRAL {
        memory.last = *controls_gear;
    }
}

/// A truck's row of the race as the places read it (`place`, `finished`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlaceRow {
    pub place: Option<u32>,
    pub finished: bool,
}

/// The places (`combatPlaces`): trucks still running by the race's places (those home first), then the wrecked, the
/// last wrecked first.
pub fn combat_places(c: &Combat, race: &[PlaceRow]) -> Vec<u32> {
    let mut alive: Vec<usize> = (0..race.len()).filter(|&i| c.trucks.get(i).is_some_and(running)).collect();
    alive.sort_by_key(|&i| race[i].place.unwrap_or(99));
    let mut out: Vec<usize> = alive.iter().copied().filter(|&i| race[i].finished).collect();
    out.extend(alive.iter().copied().filter(|&i| !race[i].finished));
    out.extend(c.order.iter().rev().copied());
    for i in 0..race.len() {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    let mut places = vec![0; race.len()];
    for (n, &i) in out.iter().enumerate() {
        if i < places.len() {
            places[i] = n as u32 + 1;
        }
    }
    places
}

/// The last truck running, when only one is left of two or more and none still running is home yet (`lastStanding`).
pub fn last_standing(c: &Combat, race: &[PlaceRow]) -> Option<usize> {
    let alive: Vec<usize> = (0..c.trucks.len()).filter(|&i| running(&c.trucks[i])).collect();
    if c.trucks.len() < 2 || alive.len() != 1 || race.iter().enumerate().any(|(i, rt)| rt.finished && c.trucks.get(i).is_some_and(running)) {
        return None;
    }
    Some(alive[0])
}

/// A truck's state for the view and the HUD (`combatTruckView`): shares of its pools, its wheels (-1 a lost one),
/// credits and standing.
pub fn combat_truck_view(c: &Combat, i: usize) -> Value {
    let (t, full) = (&c.trucks[i], &c.full);
    json!({
        "hp": t.global / full.global, "engine": t.engine / full.engine, "gearbox": t.gearbox / full.gearbox,
        "wheels": (0..4).map(|n| if t.lost[n] { -1.0 } else { t.wheels[n] / full.wheel }).collect::<Vec<_>>(),
        "credits": t.credits.floor(), "dealt": t.dealt.round(), "wrecks": t.wrecks, "wrecked": t.wrecked, "quit": t.quit,
        "cost": repair_cost(c, i),
    })
}

/*
  Online (docs/EXTENSIONS.md, "Over the network"). Truck indexes travel as vehicle numbers (net-wire.js). The owner's
  state: the end, the winner and the order the trucks went out in. Each machine's own: the trucks it judges (pools as
  shares, so a machine set to another toughness reads them in its own), and the credits it owes the others' trucks.
*/

/// `Number(x) || 0` of a JSON value.
pub(crate) fn num(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|x| !x.is_nan()).unwrap_or(0.0),
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        // `Number("")` is 0 and `Number("x")` NaN: both 0 here.
        Some(Value::String(s)) => s.trim().parse::<f64>().ok().filter(|x| !x.is_nan()).unwrap_or(0.0),
        _ => 0.0,
    }
}

/// `x | 0` of a JSON value.
pub(crate) fn int(v: Option<&Value>) -> i64 {
    let x = num(v);
    if x.is_finite() {
        (x.trunc() as i64 as i32) as i64
    } else {
        0
    }
}

/// `!!x` of a JSON value.
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

fn share_of(v: Option<&Value>) -> f64 {
    num(v).clamp(0.0, 1.0)
}

/// The owner's state (the runtime's `netState`) as sent (`combatToWire`).
pub fn combat_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let order: Vec<u32> = s.get("order").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().map(|v| vehicle_of(num(Some(v)) as usize)).collect());
    let rules = s.get("rules").filter(|r| truthy(Some(r))).map(|r| {
        json!({
            "toughness": r.get("toughness").and_then(Value::as_str).unwrap_or("undefined"),
            "credits": truthy(r.get("credits")), "startCredits": num(r.get("startCredits")),
        })
    });
    json!({
        "over": truthy(s.get("over")), "winner": vehicle_index(s.get("winner").and_then(Value::as_f64).unwrap_or(-1.0) as i64, vehicle_of),
        "order": order, "events": int(s.get("events")), "rules": rules,
    })
}

/// The owner's state back in this machine's truck order (`combatFromWire`).
pub fn combat_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>) -> Value {
    let rules = d.get("rules").filter(|r| r.is_object()).filter(|r| r.get("toughness").and_then(Value::as_str).and_then(toughness).is_some()).map(|r| {
        json!({ "toughness": r["toughness"], "credits": truthy(r.get("credits")), "startCredits": num(r.get("startCredits")).max(0.0) })
    });
    let order: Vec<i64> = d.get("order").and_then(Value::as_array).map_or_else(Vec::new, |a| a.iter().map(|v| local_index(num(Some(v)) as u32, local_of)).filter(|&i| i >= 0).collect());
    json!({
        "over": truthy(d.get("over")), "winner": local_index(num(d.get("winner")) as u32, local_of), "events": int(d.get("events")),
        "rules": rules, "order": order,
    })
}

/// The trucks one machine judges, as sent (`combatOwnToWire`): `{ trucks: { vehicle: state }, owed: { vehicle: ... } }`.
pub fn combat_own_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let mut trucks = Map::new();
    let mut owed = Map::new();
    if let Some(list) = s.get("trucks").and_then(Value::as_array) {
        for (i, e) in list.iter().enumerate() {
            if !truthy(Some(e)) {
                continue;
            }
            let mut e = e.clone();
            let by = e.get("by").and_then(Value::as_f64).unwrap_or(-1.0) as i64;
            e["by"] = json!(vehicle_index(by, vehicle_of));
            trucks.insert(vehicle_of(i).to_string(), e);
        }
    }
    if let Some(list) = s.get("owed").and_then(Value::as_array) {
        for (i, o) in list.iter().enumerate() {
            if truthy(Some(o)) && (num(o.get("hp")) > 0.0 || num(o.get("wrecks")) > 0.0) {
                owed.insert(vehicle_of(i).to_string(), json!({ "hp": o["hp"], "wrecks": o["wrecks"] }));
            }
        }
    }
    json!({ "trucks": trucks, "owed": owed })
}

/// One truck's state of the wire, read (`combatOwnFromWire`'s per-truck part; Deathmatch adds `sw`, `dt`, `rs`).
pub(crate) fn own_truck_from_wire(e: &Value, local_of: &dyn Fn(u32) -> Option<usize>) -> Map<String, Value> {
    let w: Vec<f64> = (0..4).map(|k| share_of(e.get("w").and_then(|a| a.get(k)))).collect();
    let l: Vec<bool> = (0..4).map(|k| truthy(e.get("l").and_then(|a| a.get(k)))).collect();
    let mut m = Map::new();
    m.insert("g".into(), json!(share_of(e.get("g"))));
    m.insert("e".into(), json!(share_of(e.get("e"))));
    m.insert("b".into(), json!(share_of(e.get("b"))));
    m.insert("w".into(), json!(w));
    m.insert("l".into(), json!(l));
    m.insert("cr".into(), json!(num(e.get("cr")).max(0.0)));
    m.insert("d".into(), json!(num(e.get("d")).max(0.0)));
    m.insert("wk".into(), json!(int(e.get("wk"))));
    m.insert("rp".into(), json!(int(e.get("rp"))));
    m.insert("wr".into(), json!(truthy(e.get("wr"))));
    m.insert("q".into(), json!(truthy(e.get("q"))));
    m.insert("by".into(), json!(local_index(num(e.get("by")) as u32, local_of)));
    m
}

/// The credits owed, read (`combatOwnFromWire`'s `owed`).
pub(crate) fn owed_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Vec<Value> {
    from_vehicles(d.get("owed"), local_of, count, Value::Null)
        .into_iter()
        .map(|o| if o.is_object() { json!({ "hp": num(o.get("hp")).max(0.0), "wrecks": int(o.get("wrecks")).max(0) }) } else { Value::Null })
        .collect()
}

/// Another machine's trucks back in this machine's order (`combatOwnFromWire`): `{ trucks: [state | null], owed }`.
pub fn combat_own_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let trucks: Vec<Value> = from_vehicles(d.get("trucks"), local_of, count, Value::Null)
        .into_iter()
        .map(|e| if e.is_object() { Value::Object(own_truck_from_wire(&e, local_of)) } else { Value::Null })
        .collect();
    json!({ "trucks": trucks, "owed": owed_from_wire(d, local_of, count) })
}

#[cfg(test)]
mod tests {
    // OpenMTM2 tests/combat.test.mjs (the rules' cases).
    use super::*;

    fn hit(kind: &'static str, amount: f64, side: f64, end: f64) -> Impact {
        Impact { kind, amount, side, end }
    }
    fn one(count: usize) -> Combat {
        create_combat(count, CombatOptions::default())
    }
    fn with_start(count: usize, start: f64) -> Combat {
        create_combat(count, CombatOptions { start_credits: start, ..Default::default() })
    }

    #[test]
    fn combat_is_an_extension_on_checkpoint_tracks() {
        use crate::extensions::{extension_by_id, tests::track};
        let e = extension_by_id("combat").unwrap();
        assert!((e.accepts_track)(&track("C.SIT", "circuit", "MTM2", false)));
        assert!((e.accepts_track)(&track("R.SIT", "rally", "MTM2", false)));
        assert!(!(e.accepts_track)(&track("S.SIT", "summit", "MTM2", false)));
        assert!(!(e.accepts_track)(&track("F.SIT", "freeroam", "MTM2", false)));
        assert!(!(e.accepts_track)(&track("C.SIT", "circuit", "MTM2", true)));
        assert!(e.keeps_race);
        assert_eq!(e.damage_key, Some("repair"));
        assert!(e.watch_when_out);
    }

    #[test]
    fn where_a_hit_came_from() {
        assert_eq!(impact_of([0.0, 0.0, -30.0], 20.0, None).kind, "front");
        assert_eq!(impact_of([0.0, 0.0, 30.0], 20.0, None).kind, "rear");
        assert_eq!(impact_of([30.0, 0.0, 2.0], 20.0, None).kind, "side");
        assert_eq!(impact_of([30.0, 0.0, 2.0], 20.0, None).side, -1.0, "pushed right: struck on the left");
        assert_eq!(impact_of([0.0, 40.0, 5.0], 20.0, None).kind, "landing");
        let met = impact_of([0.0, 0.0, 30.0], 20.0, Some([-6.0, 0.0, 1.0]));
        assert_eq!((met.kind, met.side, met.amount), ("side", -1.0, 20.0 * IMPACT.per_ft_s));
        assert_eq!(impact_of([0.0, 0.0, -25.0], 20.0, None).amount, 0.0, "a fence or a light knock: nothing");
        assert_eq!(impact_of([0.0, 0.0, -(IMPACT.alone_free_ft_s + 20.0)], 40.0, None).amount, 20.0 * IMPACT.per_ft_s * IMPACT.alone);
        assert_eq!(impact_of([0.0, 30.0, 0.0], 26.0, None).amount, 0.0, "an ordinary jump's landing: nothing");
        assert_eq!(impact_of([0.0, IMPACT.landing_free_ft_s + 20.0, 0.0], 60.0, None).amount, 20.0 * IMPACT.per_ft_s * IMPACT.landing);
        assert!(impact_of([0.0, 0.0, -20.0], 16.0, Some([0.0, 0.0, 5.0])).amount > impact_of([0.0, 0.0, -50.0], 46.0, None).amount);
        assert_eq!([wheel_at(1.0, 1.0), wheel_at(1.0, -1.0), wheel_at(-1.0, 1.0), wheel_at(-1.0, -1.0)], [0, 1, 2, 3]);
    }

    #[test]
    fn a_head_on_hurts_the_engine_from_behind_the_gearbox_a_side_hit_the_wheels() {
        let mut c = one(1);
        apply_hit(&mut c, 0, &hit("front", 100.0, 1.0, 1.0));
        assert!(c.trucks[0].engine < COMBAT_HP.engine);
        assert_eq!(c.trucks[0].gearbox, COMBAT_HP.gearbox);
        assert_eq!(c.trucks[0].global, COMBAT_HP.global - 100.0);
        let mut r = one(1);
        apply_hit(&mut r, 0, &hit("rear", 100.0, 1.0, 1.0));
        assert!(r.trucks[0].gearbox < COMBAT_HP.gearbox);
        assert_eq!(r.trucks[0].engine, COMBAT_HP.engine);
        let mut s = one(1);
        apply_hit(&mut s, 0, &hit("side", 100.0, -1.0, 1.0));
        assert!(s.trucks[0].wheels[1] < COMBAT_HP.wheel && s.trucks[0].wheels[3] < COMBAT_HP.wheel, "the left side");
        assert_eq!(s.trucks[0].wheels[0], COMBAT_HP.wheel);
        let mut scrape = one(1);
        apply_hit(&mut scrape, 0, &hit("front", IMPACT.least - 1.0, 1.0, 1.0));
        assert_eq!(scrape.trucks[0].engine, COMBAT_HP.engine);
    }

    #[test]
    fn a_wheel_never_comes_off_in_one_hit() {
        let mut c = one(1);
        let big = apply_hit(&mut c, 0, &hit("side", 1e6, 1.0, 1.0));
        assert_eq!(big.taken, COMBAT_HP.global * IMPACT.cap);
        assert!(big.wheels_off.is_empty());
        assert_eq!(c.trucks[0].wheels[0], COMBAT_HP.wheel * (1.0 - WHEEL_CAP));
        c.trucks[0].wheels[0] = 0.0;
        assert!(apply_hit(&mut c, 0, &hit("side", 50.0, 1.0, 1.0)).wheels_off.is_empty());
        c.trucks[0].global = COMBAT_HP.global * 0.45;
        assert_eq!(apply_hit(&mut c, 0, &hit("side", 50.0, 1.0, 1.0)).wheels_off, vec![0]);
        assert!(c.trucks[0].lost[0]);
        c.trucks[0].wheels[1] = 0.0;
        assert!(apply_hit(&mut c, 0, &hit("landing", 80.0, 1.0, 1.0)).wheels_off.is_empty());
    }

    #[test]
    fn a_truck_is_out_with_no_hit_points_or_no_wheel_and_no_credits() {
        let mut c = with_start(2, 0.0);
        c.trucks[0].global = 10.0;
        assert!(apply_hit(&mut c, 0, &hit("front", 50.0, 1.0, 1.0)).wrecked);
        assert_eq!(c.trucks[0].lost, [true, true, false, false], "the wreck tore off the front axle and its wheels");
        c.trucks[1].lost = [true, true, true, false];
        c.trucks[1].wheels[3] = 0.0;
        c.trucks[1].global = COMBAT_HP.global * 0.4;
        let last = apply_hit(&mut c, 1, &hit("rear", 40.0, -1.0, -1.0));
        assert_eq!(last.wheels_off, vec![3]);
        assert!(last.wrecked);
        assert_eq!(apply_hit(&mut c, 1, &hit("front", 50.0, 1.0, 1.0)).taken, 0.0, "a wreck takes nothing more");
        let mut rich = with_start(1, REPAIR_WHEEL);
        rich.trucks[0].lost = [true, true, true, false];
        rich.trucks[0].wheels[3] = 0.0;
        rich.trucks[0].global = COMBAT_HP.global * 0.4;
        let stuck = apply_hit(&mut rich, 0, &hit("rear", 40.0, -1.0, -1.0));
        assert_eq!(stuck.wheels_off, vec![3]);
        assert!(!stuck.wrecked);
        assert_eq!(repair(&mut rich, 0, 100.0, false).unwrap().wheels_back, vec![0]);
    }

    #[test]
    fn the_gearbox_is_out_of_the_way_until_a_wheel_is_gone() {
        let mut c = one(2);
        apply_hit(&mut c, 0, &hit("side", 100.0, 1.0, 1.0));
        assert_eq!(c.trucks[0].gearbox, COMBAT_HP.gearbox, "a side hit misses it");
        apply_hit(&mut c, 0, &hit("rear", 100.0, 1.0, 1.0));
        let shielded = COMBAT_HP.gearbox - c.trucks[0].gearbox;
        c.trucks[1].lost[0] = true;
        apply_hit(&mut c, 1, &hit("rear", 100.0, 1.0, 1.0));
        assert!(COMBAT_HP.gearbox - c.trucks[1].gearbox > shielded * 2.0, "bared by the lost wheel");
        c.trucks[0].engine = 0.0;
        c.trucks[0].gearbox = 0.0;
        assert!(running(&c.trucks[0]));
        assert!(crawling(&c, 0));
        assert!(!crawling(&c, 1));
    }

    #[test]
    fn a_rammer_takes_a_quarter() {
        assert_eq!(ram_shares(80.0, 10.0), RamShares { a: 0.25, b: 1.0, credit_a: true, credit_b: false });
        assert_eq!(ram_shares(10.0, 80.0), RamShares { a: 1.0, b: 0.25, credit_a: false, credit_b: true });
        assert_eq!(ram_shares(50.0, 45.0), RamShares { a: 1.0, b: 1.0, credit_a: true, credit_b: true });
    }

    #[test]
    fn credits_for_checkpoints_laps_hit_points_and_wrecks() {
        let mut c = with_start(2, 0.0);
        credit_progress(&mut c, 0, 3.0, 1.0);
        assert_eq!(c.trucks[0].credits, 3.0 * CREDITS.checkpoint + CREDITS.lap);
        credit_damage(&mut c, 1, 100.0, true);
        assert_eq!(c.trucks[1].credits, 100.0 * CREDITS.per_hp + CREDITS.wreck);
        assert_eq!(c.trucks[1].wrecks, 1);
        let mut off = create_combat(1, CombatOptions { credits: false, start_credits: 900.0, ..Default::default() });
        credit_progress(&mut off, 0, 5.0, 1.0);
        assert_eq!(off.trucks[0].credits, 0.0);
    }

    #[test]
    fn a_repair_puts_a_lost_wheel_back_first_then_spreads_the_credits() {
        let mut c = with_start(1, 0.0);
        {
            let t = &mut c.trucks[0];
            t.lost[2] = true;
            t.wheels[2] = 0.0;
            t.wheels[0] = 200.0;
            t.global = 500.0;
            t.engine = 100.0;
        }
        assert_eq!(repair(&mut c, 0, 10.0, false), Err("credits"));
        c.trucks[0].credits = 100.0;
        assert_eq!(repair(&mut c, 0, 10.0, false).unwrap().spent, 100.0);
        assert!(c.trucks[0].lost[2], "too few for the lost wheel");
        let share = |now: f64, before: f64, full: f64| (now - before) / (full - before);
        let t = &c.trucks[0];
        let s = share(t.global, 500.0, COMBAT_HP.global);
        assert!(s > 0.0);
        assert!((share(t.engine, 100.0, COMBAT_HP.engine) - s).abs() < 1e-9);
        assert!((share(t.wheels[0], 200.0, COMBAT_HP.wheel) - s).abs() < 1e-9);
        assert_eq!(t.gearbox, COMBAT_HP.gearbox);
        let g = t.global;
        c.trucks[0].credits = REPAIR_WHEEL + 200.0;
        let done = repair(&mut c, 0, 20.0, false).unwrap();
        assert_eq!(done.wheels_back, vec![2]);
        assert!(!c.trucks[0].lost[2]);
        assert_eq!(done.spent, REPAIR_WHEEL + 200.0);
        assert!(c.trucks[0].wheels[2] > COMBAT_HP.wheel * REPAIR_WHEEL_BACK);
        assert!(c.trucks[0].global > g && c.trucks[0].global < COMBAT_HP.global);
        c.trucks[0].credits = 1e6;
        assert_eq!(repair(&mut c, 0, 21.0, false), Err("cooling"));
        repair(&mut c, 0, 20.0 + REPAIR_COOL_S, false).unwrap();
        assert!(repair_cost(&c, 0) <= 0.0);
        assert_eq!(repair(&mut c, 0, 99.0, false), Err("whole"));
        let (credits, repairs) = (c.trucks[0].credits, c.trucks[0].repairs);
        assert_eq!(repair(&mut c, 0, 99.0, true).unwrap(), Repaired { spent: 0.0, wheels_back: vec![] }, "a part back on costs nothing");
        assert_eq!((c.trucks[0].credits, c.trucks[0].repairs), (credits, repairs + 1));
        wreck(&mut c, 0, -1);
        assert_eq!(repair(&mut c, 0, 200.0, false), Err("wrecked"));
    }

    #[test]
    fn a_hit_between_trucks_goes_by_their_speed_and_a_fight_fades() {
        assert_eq!(closing_speed(90.0, -90.0), 0.0);
        assert_eq!(closing_speed(90.0, -60.0), 30.0);
        assert_eq!(closing_speed(40.0, 40.0), 80.0);
        assert_eq!(truck_share(closing_speed(90.0, -80.0)), 0.0);
        assert_eq!(truck_share(closing_speed(90.0, 0.0)), 1.0);
        assert_eq!(engage_share(0.0), 1.0);
        assert_eq!(engage_share(ENGAGE.full_s), 1.0);
        let mid = engage_share((ENGAGE.full_s + ENGAGE.gone_s) / 2.0);
        assert!(mid > 0.4 && mid < 0.6);
        assert_eq!(engage_share(ENGAGE.gone_s), 0.0);
        assert_eq!(engage_share(10.0), 0.0);
        assert_eq!(engage_share(-0.1), 1.0);
    }

    #[test]
    fn leaning_costs_nothing_a_flip_at_speed_a_little() {
        assert_eq!(truck_share(5.0), 0.0);
        assert_eq!(truck_share(IMPACT.truck_free_ft_s), 0.0);
        assert_eq!(truck_share(IMPACT.truck_full_ft_s), 1.0);
        assert_eq!(truck_share(100.0), 1.0);
        assert_eq!(roll_cost(20.0), 0.0);
        assert!(roll_cost(100.0) > 0.0 && roll_cost(100.0) <= ROLL_MOST);
        let mut c = one(1);
        let r = apply_hit(&mut c, 0, &hit("roll", roll_cost(100.0), 1.0, 1.0));
        assert!(r.taken > 0.0 && r.taken < COMBAT_HP.global * 0.06);
        assert_eq!(c.trucks[0].engine, COMBAT_HP.engine);
        assert_eq!(c.trucks[0].wheels, [COMBAT_HP.wheel; 4]);
    }

    #[test]
    fn a_hurt_engine_and_gearbox() {
        let mut c = one(1);
        assert_eq!(engine_power(&c, 0), 1.0);
        c.trucks[0].engine = 1e-6;
        assert!((engine_power(&c, 0) - ENGINE_FLOOR).abs() < 1e-6);
        c.trucks[0].engine = 0.0;
        assert_eq!(engine_power(&c, 0), CRAWL_THROTTLE);
        let second = gear::FIRST + 1;
        let healthy = one(1);
        let (mut memory, mut g) = (GearMemory::default(), second);
        gearbox_step(&healthy, 0, &mut g, &mut memory, 1.0, 0.0);
        assert_eq!(g, second);
        let mut worn = one(1);
        worn.trucks[0].gearbox = 30.0;
        let (mut m2, mut g2) = (GearMemory::default(), second);
        gearbox_step(&worn, 0, &mut g2, &mut m2, 1.0, 0.0);
        assert_eq!(g2, gear::NEUTRAL);
        gearbox_step(&worn, 0, &mut g2, &mut m2, 1.2, 0.0);
        assert_eq!(g2, gear::NEUTRAL);
        g2 = gear::NEUTRAL;
        gearbox_step(&worn, 0, &mut g2, &mut m2, 2.0, 0.0);
        assert_eq!(g2, second);
        gearbox_step(&worn, 0, &mut g2, &mut m2, 2.1, 0.0);
        assert_eq!(g2, second, "it stays in");
        worn.trucks[0].gearbox = 0.0;
        let third = gear::FIRST + 2;
        let mut g3 = third;
        gearbox_step(&worn, 0, &mut g3, &mut GearMemory { last: third, miss_until: 0.0, target: None }, 5.0, 0.99);
        assert_eq!(g3, gear::FIRST);
    }

    #[test]
    fn the_places_and_the_last_truck_standing() {
        let mut c = one(4);
        let row = |place: u32| PlaceRow { place: Some(place), finished: false };
        let race = [row(2), row(1), row(3), row(4)];
        wreck(&mut c, 1, -1);
        wreck(&mut c, 3, -1);
        assert_eq!(combat_places(&c, &race), vec![1, 4, 2, 3]);
        assert_eq!(last_standing(&c, &race), None);
        quit(&mut c, 2);
        assert!(!running(&c.trucks[2]));
        assert_eq!(last_standing(&c, &race), Some(0));
        let home = [PlaceRow { place: None, finished: true }, PlaceRow::default(), PlaceRow::default(), PlaceRow::default()];
        assert_eq!(last_standing(&c, &home), None);
    }

    // tests/combat.test.mjs "a wreck tears off the struck end's axle: its wheels still on fly, one or two, and the axle
    // counts as lost"
    #[test]
    fn a_wreck_tears_off_the_struck_ends_axle() {
        let mut lost = [false; 4];
        assert_eq!(wreck_shed(&mut lost, 1.0), vec![0, 1]);
        assert_eq!(lost, [true, true, false, false]);
        let mut one_left = [true, false, false, false];
        assert_eq!(wreck_shed(&mut one_left, 1.0), vec![1], "one wheel flies");
        let mut bare = [true, true, false, true];
        assert_eq!(wreck_shed(&mut bare, 1.0), vec![2], "the front bare: the rear axle goes");
        assert!(wreck_shed(&mut [true; 4], -1.0).is_empty());
        let view = json!({ "wrecked": true, "wheels": [-1, -1, 0.5, 0.2] });
        assert_eq!(axles_lost(Some(&view)), [true, false]);
        assert_eq!(axles_lost(Some(&json!({ "wrecked": false, "wheels": [-1, -1, -1, -1] }))), [false, false]);
        let mut c = with_start(1, 0.0);
        c.trucks[0].global = 5.0;
        let r = apply_hit(&mut c, 0, &hit("rear", 50.0, 1.0, -1.0));
        assert!(r.wrecked);
        assert_eq!(r.wheels_off, vec![2, 3]);
    }

    #[test]
    fn the_wire_carries_the_owners_state_and_each_machines_trucks() {
        let vof = |i: usize| i as u32 + 1;
        let other = |v: u32| [1usize, 0].get(v as usize - 1).copied();
        let s = json!({ "over": true, "winner": 1, "order": [0], "events": 1, "rules": { "toughness": "tough", "credits": false, "startCredits": 9 } });
        let back = combat_from_wire(&combat_to_wire(&s, &vof), &other);
        assert_eq!(back["winner"], json!(0));
        assert_eq!(back["order"], json!([1]));
        assert_eq!(back["rules"]["toughness"], json!("tough"));
        assert_eq!(back["rules"]["credits"], json!(false));
        let own = json!({ "trucks": [{ "g": 0.5, "e": 1, "b": 1, "w": [1, 1, 0.2, -1], "l": [false, false, false, true], "cr": 30, "d": 10, "wk": 0, "rp": 1, "wr": false, "q": false, "by": -1 }, null], "owed": [null, { "hp": 12, "wrecks": 1 }] });
        let wire = combat_own_to_wire(&own, &vof);
        assert_eq!(wire["owed"]["2"], json!({ "hp": 12, "wrecks": 1 }));
        let them = combat_own_from_wire(&wire, &other, 2);
        assert_eq!(them["trucks"][0], Value::Null);
        assert_eq!(them["trucks"][1]["g"], json!(0.5));
        assert_eq!(them["trucks"][1]["w"][3], json!(0.0), "a share is held to 0 to 1");
        assert_eq!(them["trucks"][1]["by"], json!(-1));
        assert_eq!(them["owed"][0], json!({ "hp": 12.0, "wrecks": 1 }));
    }

    #[test]
    fn another_machines_rules_keep_every_pool_at_its_share() {
        let mut c = one(2);
        c.trucks[0].global = 500.0;
        c.trucks[1].credits = 900.0;
        adopt_rules(&mut c, "tough", true, 100.0);
        assert_eq!(c.trucks[0].global, 750.0);
        assert_eq!(c.full.global, 1500.0);
        assert_eq!(c.trucks[0].credits, 100.0, "never earned or spent: the owner's start");
        assert_eq!(c.trucks[1].credits, 900.0, "its own");
        adopt_rules(&mut c, "tough", false, 100.0);
        assert_eq!(c.trucks[1].credits, 0.0);
    }
}
