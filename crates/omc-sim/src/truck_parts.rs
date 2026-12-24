//! Destructible trucks (MTM2.2's `TRUCK\<name>.TR2`; OpenMTM2 docs/DESTRUCTIBLE_TRUCKS.md): when a truck's parts hang
//! from their hinges and come off, and the loose part that is thrown. Ports OpenMTM2 `src/game/truck-parts.js`, and
//! `src/game/loose-cap.js` in the session's loose boxes (`Session::add_loose_box`). It is a sight only: nothing here
//! changes how a truck drives, its hit points or whether it is wrecked.
//!
//! - With hit points (Combat, Deathmatch, Wheels damage): every part of every truck has the same pool, worn by the hits
//!   that count on its zones as the wheel at that corner is worn (`Session::wear_parts`, called by those modes' own
//!   damage). It hangs once a third of its pool is gone and comes off on the next counted hit to one of its zones once
//!   the pool is empty.
//! - With crash damage alone (`contact`, the hull's contacts): it hangs once one of its zones is at level 2, and comes
//!   off on a hit to one of its zones that was hurt before it, one of the two at level 3 and the other at 2 or more. A
//!   contact lasts many steps; it is one hit until the point has been clear for `HIT_GAP_S`.
//!
//! The parts are fibreglass: a dent bends them more than the frame (omc-rules `crush_vertices`).
//!
//! Each truck's parts are judged by the machine that drives it; the others are told which are off (`adopt_parts`).
//!
//! Departures: the loose boxes are the session's, as the loose wheels' are; the rules return what comes off and the
//! session throws it. The kick and the spin come from a seeded generator, where the JS asks `Math.random`.

use crate::extensions::loose_wheels_core::{to_body, to_world};
use crate::session::Session;
use omc_rules::extensions::combat::{wheel_at, Impact, IMPACT, SHARE_FRONT, SHARE_LANDING, SHARE_REAR, SHARE_SIDE};
use omc_rules::extensions::combat_debris::Seeded;
pub use omc_rules::truck_parts::{hinge_matrix, Hinge, PartSpec, PartsState, LAMPS_S};
use openphotex_sim::mtm2::{create_box, matrix_to_euler, record_zone_hit, zone_dent, zone_level, DAMAGE_ZONES};

/// A part's pool, whatever the race's toughness; the share of it one hit takes at most; it hangs at this share.
pub const POOL: f64 = 120.0;
pub const CAP_SHARE: f64 = 0.4;
pub const HANG_AT: f64 = 0.65;
/// Crash damage alone: the level of a zone that lets a part hang; the zone's level before a hit and the hit's own that
/// together take it off.
pub const HANG_LEVEL: u32 = 2;
pub const OFF_LEVELS: u32 = 5;
pub const HIT_GAP_S: f64 = 0.25;
/// A loose part: its mass (slugs), the least and most speed it is thrown at (ft/s).
pub const SLUGS: f64 = 1.0;
pub const KICK_FT_S: [f64; 2] = [5.0, 15.0];
/// The least a loose part's box measures on an axis, feet, as a level box's.
pub const LEAST_BOX_FT: f64 = 0.5;

/// The session's list the loose parts are in, after the mode's and the mutator's (`OWNER_MODE`, `OWNER_MUTATOR`).
pub const OWNER_PARTS: u8 = 2;

/// A loose part, for the drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct LoosePart {
    pub id: u64,
    pub truck: usize,
    pub part: usize,
    pub pos: [f64; 3],
    pub matrix: [f64; 9],
    /// Seconds since it came off.
    pub age: f64,
}

/// What the race screen is told (`view`): each truck's masks (`None` without parts), and the loose parts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartsView {
    pub trucks: Vec<Option<PartsState>>,
    pub loose: Vec<LoosePart>,
}

fn times(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    std::array::from_fn(|i| {
        let (r, k) = (i / 3, i % 3);
        a[r * 3] * b[k] + a[r * 3 + 1] * b[3 + k] + a[r * 3 + 2] * b[6 + k]
    })
}

/// What a counted hit takes from a wheel at each hull point's corner, by zone (`zoneWear`): the impact's amount by
/// Combat's shares, near the blow and far from it.
pub fn zone_wear(scrape_points: &[[f64; 3]], impact: &Impact) -> Vec<f64> {
    if !(impact.amount >= IMPACT.least) {
        return Vec::new();
    }
    let near = wheel_at(impact.end, impact.side);
    let (at_near, at_far, across) = match impact.kind {
        "front" => (SHARE_FRONT.1, SHARE_FRONT.2, 1),
        "rear" => (SHARE_REAR.1, SHARE_REAR.2, 1),
        "side" => (SHARE_SIDE.0, SHARE_SIDE.1, 2),
        // A roll goes over every corner alike.
        "roll" => return vec![impact.amount; scrape_points.len()],
        _ => return vec![impact.amount * SHARE_LANDING.1; scrape_points.len()],
    };
    scrape_points
        .iter()
        .map(|p| {
            let wheel = wheel_at(if p[2] >= 0.0 { 1.0 } else { -1.0 }, if p[0] >= 0.0 { 1.0 } else { -1.0 });
            if wheel == near {
                impact.amount * at_near
            } else if wheel == near ^ across {
                impact.amount * at_far
            } else {
                0.0
            }
        })
        .collect()
}

/// Whether a hit of this kind can take a part off: a landing or a roll only wears it (`takesParts`).
pub fn takes_parts(kind: &str) -> bool {
    kind != "landing" && kind != "roll"
}

/// One truck's parts.
#[derive(Debug, Clone)]
struct TruckState {
    parts: Vec<PartSpec>,
    pools: Vec<f64>,
    off: u32,
    hanging: u32,
    /// Crash damage alone: the zones' levels, when each was last touched and its level as that hit began.
    code: u32,
    touched_at: [f64; DAMAGE_ZONES + 1],
    level_before: [u32; DAMAGE_ZONES + 1],
}

impl TruckState {
    fn hang(&mut self, k: usize) {
        if self.parts[k].hinge.is_some() {
            self.hanging |= 1 << k;
        }
    }

    /// Part `k` comes off, struck on `zone`.
    fn take_off(&mut self, k: usize, zone: usize) -> TakenOff {
        let hung = self.hanging & (1 << k) != 0;
        self.off |= 1 << k;
        self.hanging &= !(1 << k);
        self.pools[k] = 0.0;
        TakenOff { part: k, zone, hung }
    }
}

/// A part that comes off: the zone struck, and whether it was hanging.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TakenOff {
    part: usize,
    zone: usize,
    hung: bool,
}

/// A loose part as thrown: its box is the session's.
#[derive(Debug, Clone, Copy)]
struct Thrown {
    id: u64,
    truck: usize,
    part: usize,
    since: f64,
}

/// The parts of a race's trucks (`createTruckParts`).
#[derive(Debug, Clone)]
pub struct TruckParts {
    on: bool,
    hit_points: bool,
    state: Vec<Option<TruckState>>,
    thrown: Vec<Thrown>,
    next_id: u64,
    rand: Seeded,
}

impl TruckParts {
    /// `specs[i]` is truck i's parts, none without; `enabled` whether crash damage is on.
    pub fn new(specs: Vec<Vec<PartSpec>>, enabled: bool) -> TruckParts {
        let state = specs
            .into_iter()
            .map(|mut parts| {
                parts.truncate(16);
                (!parts.is_empty()).then(|| TruckState {
                    pools: vec![POOL; parts.len()],
                    parts,
                    off: 0,
                    hanging: 0,
                    code: 0,
                    touched_at: [f64::NEG_INFINITY; DAMAGE_ZONES + 1],
                    level_before: [0; DAMAGE_ZONES + 1],
                })
            })
            .collect();
        TruckParts { on: enabled, hit_points: false, state, thrown: Vec::new(), next_id: 1, rand: Seeded::new(0x7052_7432) }
    }

    /// Whether any truck of the race has parts (`any`).
    pub fn any(&self) -> bool {
        self.state.iter().any(Option::is_some)
    }

    fn of(&mut self, i: usize) -> Option<&mut TruckState> {
        self.state.get_mut(i).and_then(Option::as_mut)
    }

    /// Whether truck `i` has a part off or hanging: something for a repair (`missing`).
    pub fn missing(&self, i: usize) -> bool {
        self.state.get(i).and_then(Option::as_ref).is_some_and(|t| (t.off | t.hanging) != 0)
    }

    /// A mode with hit points runs (Combat's damage, Loose Wheels): it wears the parts, and the contacts leave them
    /// (`useHitPoints`).
    pub fn use_hit_points(&mut self) {
        self.hit_points = true;
    }

    /// With hit points: a hit that counts on truck `i` (`wear`). `amounts[z - 1]` is what the hit takes from a wheel at
    /// zone z's corner; a part loses the most of its zones'.
    fn wear(&mut self, i: usize, amounts: &[f64], takes: bool) -> Vec<TakenOff> {
        let mut out = Vec::new();
        let on = self.on;
        let Some(t) = self.of(i).filter(|_| on) else { return out };
        for k in 0..t.parts.len() {
            if t.off & (1 << k) != 0 {
                continue;
            }
            let (mut zone, mut amount) = (0, 0.0);
            for &z in &t.parts[k].zones {
                let a = z.checked_sub(1).and_then(|z| amounts.get(z)).copied().unwrap_or(0.0);
                if a > amount {
                    (zone, amount) = (z, a);
                }
            }
            if zone == 0 {
                continue;
            }
            let before = t.pools[k];
            t.pools[k] = (before - amount.min(POOL * CAP_SHARE)).max(0.0);
            if before <= 0.0 && takes {
                out.push(t.take_off(k, zone));
            } else if t.pools[k] <= POOL * HANG_AT {
                t.hang(k);
            }
        }
        out
    }

    /// With crash damage alone: one step of truck `i`'s hull contacts, `depths` by hull point, at the impact force
    /// `force` (`contact`).
    fn contact(&mut self, i: usize, depths: &[f64], force: f64, time: f64) -> Vec<TakenOff> {
        let mut out = Vec::new();
        let on = self.on && !self.hit_points;
        let Some(t) = self.of(i).filter(|_| on) else { return out };
        for zone in 1..=DAMAGE_ZONES {
            if !(depths[zone - 1] >= -0.25) {
                continue;
            }
            let z = zone as u32;
            if time - t.touched_at[zone] > HIT_GAP_S {
                t.level_before[zone] = zone_level(t.code, z);
            }
            t.touched_at[zone] = time;
            let hit = record_zone_hit(t.code, z, force);
            t.code = hit.code;
            if zone_level(t.code, z) < HANG_LEVEL {
                continue;
            }
            for k in 0..t.parts.len() {
                if t.off & (1 << k) != 0 || !t.parts[k].zones.contains(&zone) {
                    continue;
                }
                if hit.level >= HANG_LEVEL && hit.level + t.level_before[zone] >= OFF_LEVELS {
                    out.push(t.take_off(k, zone));
                } else {
                    t.hang(k);
                }
            }
        }
        out
    }

    /// Truck `i`'s parts back on and whole (`restore`). Returns whether any was off or hanging.
    pub fn restore(&mut self, i: usize) -> bool {
        let missing = self.missing(i);
        if let Some(t) = self.of(i) {
            t.pools.fill(POOL);
            t.off = 0;
            t.hanging = 0;
            t.code = 0;
            t.level_before = [0; DAMAGE_ZONES + 1];
        }
        missing
    }

    /// The Crash Damage key: off puts every truck's parts back and keeps them on (`setEnabled`).
    pub fn set_enabled(&mut self, on: bool) {
        self.on = on;
        if !on {
            for i in 0..self.state.len() {
                self.restore(i);
            }
        }
    }

    /// A loaded race: truck `i`'s damage code as it was saved, its parts hanging by it; which were off is not saved
    /// (`seed`).
    pub fn seed(&mut self, i: usize, code: u32) {
        let on = self.on;
        let Some(t) = self.of(i).filter(|_| on) else { return };
        t.code = code;
        for k in 0..t.parts.len() {
            if t.parts[k].zones.iter().any(|&z| zone_level(code, z as u32) >= HANG_LEVEL) {
                t.hang(k);
            }
        }
    }

    /// Another machine's truck `i` as it judged it: its parts off and hanging (`adopt`).
    fn adopt(&mut self, i: usize, off: u32, hanging: u32) -> Vec<TakenOff> {
        let mut out = Vec::new();
        let on = self.on;
        let Some(t) = self.of(i).filter(|_| on) else { return out };
        for k in 0..t.parts.len() {
            if off & (1 << k) != 0 && t.off & (1 << k) == 0 {
                let zone = t.parts[k].zones.first().copied().unwrap_or(0);
                out.push(t.take_off(k, zone));
            }
        }
        let known = (1u32 << t.parts.len()) - 1;
        t.off = off & known;
        t.hanging = hanging & known & !t.off;
        for k in 0..t.parts.len() {
            if t.off & (1 << k) == 0 && t.pools[k] <= 0.0 {
                t.pools[k] = POOL;
            }
        }
        out
    }
}

impl Session {
    /// Part `o.part` of truck `i`, just off, as a loose box (`throwPart`): at its pivot, turned as it hung, with the
    /// truck's motion there and a push away.
    fn throw_part(&mut self, i: usize, o: TakenOff) {
        let (Some(t), Some(Some(own))) = (self.trucks.get(i), self.parts.state.get(i)) else { return };
        let (s, p) = (&t.state, &own.parts[o.part]);
        let at = to_world(&s.matrix, &p.pivot);
        let size: [f64; 3] = std::array::from_fn(|a| (p.max[a] - p.min[a]).max(LEAST_BOX_FT));
        let turned = match (o.hung, &p.hinge) {
            (true, Some(h)) => times(&s.matrix, &hinge_matrix(h)),
            _ => s.matrix,
        };
        let mut b = create_box(&std::array::from_fn(|a| s.pos[a] + at[a]), &size, SLUGS, &matrix_to_euler(&turned));
        // The body's velocity at the pivot (its own and the turn's, w x r with w the rates about x, y and z), and a push
        // away from the truck, against the way the struck zone is dented.
        let (w, r) = ([s.rates[1], s.rates[2], s.rates[0]], p.pivot);
        let push = zone_dent(o.zone).1;
        let length = (push[0] * push[0] + push[1] * push[1] + push[2] * push[2]).sqrt();
        let rand = &mut self.parts.rand;
        let kick = (KICK_FT_S[0] + rand.next() * (KICK_FT_S[1] - KICK_FT_S[0])) / if length > 0.0 { length } else { 1.0 };
        b.vel = to_world(
            &s.matrix,
            &[
                s.bvel[0] + w[1] * r[2] - w[2] * r[1] - push[0] * kick,
                s.bvel[1] + w[2] * r[0] - w[0] * r[2] - push[1] * kick,
                s.bvel[2] + w[0] * r[1] - w[1] * r[0] - push[2] * kick,
            ],
        );
        b.bvel = to_body(&b.matrix, &b.vel);
        b.rates = std::array::from_fn(|a| s.rates[a] + (rand.next() - 0.5) * 4.0);
        let id = self.parts.next_id;
        self.parts.next_id += 1;
        self.parts.thrown.push(Thrown { id, truck: i, part: o.part, since: self.now() });
        self.add_loose_box(OWNER_PARTS, id, b);
        let mut thrown = std::mem::take(&mut self.parts.thrown);
        thrown.retain(|l| self.loose_box(OWNER_PARTS, l.id).is_some());
        self.parts.thrown = thrown;
    }

    /// A hit that counts on truck `i`, in a mode with hit points: its parts worn as the wheel at their corner is.
    pub(crate) fn wear_parts(&mut self, i: usize, impact: &Impact) {
        if !self.parts.any() {
            return;
        }
        let amounts = zone_wear(&self.trucks[i].params.scrape_points, impact);
        for o in self.parts.wear(i, &amounts, takes_parts(impact.kind)) {
            self.throw_part(i, o);
        }
    }

    /// The parts of the trucks this machine drives, by this step's hull contacts.
    pub(crate) fn parts_contacts(&mut self) {
        if !self.parts.any() {
            return;
        }
        for i in 0..self.trucks.len() {
            if self.trucks[i].remote {
                continue;
            }
            let (depths, force, now) = (self.trucks[i].state.depths, self.trucks[i].state.impact_force, self.now());
            for o in self.parts.contact(i, &depths, force, now) {
                self.throw_part(i, o);
            }
        }
    }

    /// Another machine's truck `i`: which of its parts are off and hanging, a part newly off thrown here too.
    pub(crate) fn adopt_parts(&mut self, i: usize, off: u32, hanging: u32) {
        for o in self.parts.adopt(i, off, hanging) {
            self.throw_part(i, o);
        }
    }

    /// The trucks' parts for the drawing, none when no truck has any.
    pub fn parts_view(&self) -> Option<PartsView> {
        self.parts.any().then(|| PartsView {
            trucks: self.parts.state.iter().map(|t| t.as_ref().map(|t| PartsState { off: t.off, hanging: t.hanging })).collect(),
            loose: self
                .parts
                .thrown
                .iter()
                .filter_map(|l| {
                    let b = self.loose_box(OWNER_PARTS, l.id)?;
                    Some(LoosePart { id: l.id, truck: l.truck, part: l.part, pos: b.pos, matrix: b.matrix, age: self.now() - l.since })
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOW: f64 = 5000.0;
    const MID: f64 = 20000.0;
    const HIGH: f64 = 40000.0;

    fn hood() -> PartSpec {
        PartSpec { min: [-2.0, 1.0, 4.0], max: [2.0, 1.5, 8.0], pivot: [0.0, 1.5, 4.0], hinge: Some(Hinge { axis: [1.0, 0.0, 0.0], angle: -0.9 }), zones: vec![3, 4] }
    }
    fn bumper() -> PartSpec {
        PartSpec { hinge: None, zones: vec![1], ..hood() }
    }
    fn parts() -> TruckParts {
        TruckParts::new(vec![vec![hood(), bumper()], Vec::new()], true)
    }
    fn touching(zone: usize) -> [f64; 16] {
        let mut d = [-9.0; 16];
        d[zone - 1] = 0.0;
        d
    }
    fn masks(p: &TruckParts) -> (u32, u32) {
        let t = p.state[0].as_ref().unwrap();
        (t.off, t.hanging)
    }

    #[test]
    fn hit_points_wear_hang_and_take_off() {
        let mut p = parts();
        let hit = [0.0, 0.0, 500.0];
        assert!(p.wear(0, &[0.0, 0.0, 20.0], true).is_empty());
        assert_eq!(masks(&p), (0, 0));
        // At most 48 a hit: 52 (hangs), 4, 0, then off.
        for _ in 0..3 {
            assert!(p.wear(0, &hit, true).is_empty());
            assert_eq!(masks(&p), (0, 1));
        }
        assert!(p.wear(0, &hit, false).is_empty(), "a landing never takes it off");
        assert_eq!(p.wear(0, &hit, true), [TakenOff { part: 0, zone: 3, hung: true }]);
        assert_eq!(masks(&p), (1, 0));
        assert!(p.missing(0) && !p.missing(1));
        assert!(p.restore(0) && !p.restore(0) && !p.restore(1));
        // Without a hinge: worn, never hanging.
        for _ in 0..3 {
            assert!(p.wear(0, &[60.0], true).is_empty());
        }
        assert_eq!(masks(&p), (0, 0));
        assert_eq!(p.wear(0, &[60.0], true).len(), 1);
        assert!(p.wear(1, &hit, true).is_empty(), "a truck without parts");
    }

    #[test]
    fn crash_damage_takes_a_part_off_on_the_next_hard_hit() {
        let mut p = parts();
        assert!(p.contact(0, &touching(3), LOW, 1.0).is_empty());
        assert_eq!(masks(&p), (0, 0));
        // One hit, however many steps it lasts: it hangs.
        for n in 0..60 {
            assert!(p.contact(0, &touching(3), HIGH, 3.0 + f64::from(n) / 60.0).is_empty());
        }
        assert_eq!(masks(&p), (0, 1));
        assert!(p.contact(0, &touching(3), LOW, 5.0).is_empty(), "a scrape leaves it");
        assert_eq!(p.contact(0, &touching(3), MID, 6.0).len(), 1);
        assert_eq!(masks(&p), (1, 0));
        // Of the two hits one is at level 3 and the other at 2 at least, in either order.
        for (first, then, off) in [(MID, HIGH, 1), (MID, MID, 0), (HIGH, LOW, 0), (LOW, HIGH, 0)] {
            let mut p = parts();
            p.contact(0, &touching(3), first, 1.0);
            assert_eq!(p.contact(0, &touching(3), then, 2.0).len(), off, "{first} then {then}");
        }
        // A mode with hit points: the contacts leave the parts.
        let mut q = parts();
        q.use_hit_points();
        assert!(q.contact(0, &touching(3), HIGH, 1.0).is_empty());
        assert_eq!(masks(&q), (0, 0));
    }

    #[test]
    fn off_seeded_and_adopted() {
        let mut p = parts();
        p.set_enabled(false);
        assert!(p.contact(0, &touching(3), HIGH, 1.0).is_empty() && p.wear(0, &[0.0, 0.0, 60.0], true).is_empty());
        p.seed(0, 2 << 6);
        assert_eq!(masks(&p), (0, 0));
        p.set_enabled(true);
        p.seed(0, 2 << 6);
        assert_eq!(masks(&p), (0, 1), "a saved race's level 2 zone 3");
        assert_eq!(p.adopt(0, 0b111, 0b010).len(), 2, "both parts it has");
        assert_eq!(masks(&p), (0b11, 0));
        assert!(p.adopt(0, 0b01, 0b10).is_empty());
        assert_eq!(masks(&p), (0b01, 0b10));
        assert_eq!(p.state[0].as_ref().unwrap().pools, [0.0, POOL]);
        assert!(p.adopt(1, 1, 1).is_empty() && p.adopt(9, 1, 1).is_empty());
    }

    #[test]
    fn wear_by_corner() {
        let points = [[3.0, 0.0, 6.0], [-3.0, 0.0, 6.0], [3.0, 0.0, -6.0], [-3.0, 0.0, -6.0]];
        let hit = |kind, amount| Impact { kind, amount, side: 1.0, end: 1.0 };
        let near = |got: Vec<f64>, want: [f64; 4]| assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{got:?}");
        near(zone_wear(&points, &hit("front", 100.0)), [60.0, 20.0, 0.0, 0.0]);
        near(zone_wear(&points, &hit("side", 100.0)), [80.0, 0.0, 40.0, 0.0]);
        near(zone_wear(&points, &hit("landing", 100.0)), [10.0; 4]);
        near(zone_wear(&points, &hit("roll", 50.0)), [50.0; 4]);
        assert!(zone_wear(&points, &hit("front", IMPACT.least / 2.0)).is_empty());
    }
}
