//! Crash damage in a race, ported from OpenMTM2 `src/game/crash-damage.js` (MONSTER_EXE_ANALYSIS.md section 10): each
//! truck's damage code (12 zones of two bits), the switch, and what a frame's hull contacts do. The simulation reports
//! the hull points in contact since the last frame, `(zone, steps, force)`; each step is one call of the game's
//! routine, which raises the zone's level to the force's and pushes the body's vertices (`dent`). Pure.

use crate::replay::{damage_zones, DENT_STEPS};
use openphotex_sim::mtm2::{is_damaged, record_zone_hit, zone_level, DAMAGE_ZONES};

/// Steps handled for one zone in one frame, so a long stall cannot flatten a model.
pub const MAX_STEPS_PER_FRAME: u32 = 6;

/// One zone's contacts of a frame (the session's `damage` entries).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    pub zone: u32,
    pub steps: u32,
    pub force: f64,
}

/// `createCrashDamage`: every truck's code and the switch.
#[derive(Debug, Clone, PartialEq)]
pub struct CrashDamage {
    codes: Vec<u32>,
    on: bool,
}

impl CrashDamage {
    pub fn new(count: usize, enabled: bool) -> CrashDamage {
        CrashDamage { codes: vec![0; count], on: enabled }
    }

    pub fn enabled(&self) -> bool {
        self.on
    }

    /// Whether truck `i` is damaged (its hull impacts sound different).
    pub fn damaged(&self, i: usize) -> bool {
        self.codes.get(i).is_some_and(|&c| is_damaged(c))
    }

    pub fn code(&self, i: usize) -> u32 {
        self.codes.get(i).copied().unwrap_or(0)
    }

    pub fn codes(&self) -> &[u32] {
        &self.codes
    }

    /// Truck `i`'s contacts of one frame; `dent(zone, level)` pushes the body. Returns the number of dents made.
    pub fn contacts(&mut self, i: usize, entries: &[Contact], mut dent: impl FnMut(u32, u32)) -> u32 {
        if !self.on || entries.is_empty() || i >= self.codes.len() {
            return 0;
        }
        let mut made = 0;
        for e in entries {
            if !(1..=DAMAGE_ZONES as u32).contains(&e.zone) {
                continue;
            }
            let hit = record_zone_hit(self.codes[i], e.zone, e.force);
            self.codes[i] = hit.code;
            for _ in 0..e.steps.min(MAX_STEPS_PER_FRAME) {
                dent(e.zone, hit.level);
                made += 1;
            }
        }
        made
    }

    /// `adopt`: a code from elsewhere (a remote owner, a saved race) replaces this one. A zone that appears or worsens is
    /// pushed in `DENT_STEPS` times, as a replay does; a lighter code repairs the body first. Returns whether it changed.
    pub fn adopt(&mut self, i: usize, code: u32, mut dent: impl FnMut(u32, u32), mut repair: impl FnMut()) -> bool {
        let Some(&now) = self.codes.get(i) else { return false };
        if code == now {
            return false;
        }
        adopt_dents(now, code, &mut dent, &mut repair);
        self.codes[i] = code;
        true
    }

    /// Truck `i` repaired (a mode's repair): its code cleared and its body put right.
    pub fn repair_one(&mut self, i: usize, repair: impl FnOnce()) {
        if let Some(c) = self.codes.get_mut(i) {
            *c = 0;
            repair();
        }
    }

    /// The Crash Damage key: flips the switch; switching off repairs every truck (`repair(i)`). Returns the new state.
    pub fn toggle(&mut self, mut repair: impl FnMut(usize)) -> bool {
        self.on = !self.on;
        if !self.on {
            self.codes.fill(0);
            for i in 0..self.codes.len() {
                repair(i);
            }
        }
        self.on
    }
}

/// The dents that take a body drawn at code `now` to code `code` (replay.js and `adopt`): a lighter zone repairs the
/// body first (`repair`), then each zone above what the body shows is pushed `DENT_STEPS` times. Returns the code the
/// pushes started from.
pub fn adopt_dents(now: u32, code: u32, dent: &mut impl FnMut(u32, u32), repair: &mut impl FnMut()) -> u32 {
    let worse = damage_zones(code).iter().any(|&(zone, level)| level > zone_level(now, zone));
    let better = damage_zones(now).iter().any(|&(zone, level)| level > zone_level(code, zone));
    let mut from = now;
    if better {
        repair();
        from = 0;
    }
    if worse || better {
        for (zone, level) in damage_zones(code) {
            if level <= zone_level(from, zone) {
                continue;
            }
            for _ in 0..DENT_STEPS {
                dent(zone, level);
            }
        }
    }
    from
}

/// The message the key shows (0x584c2d to 0x584c70): "Crash damage on", or off with the trucks repaired.
pub fn crash_damage_message(on: bool, trucks: usize) -> &'static str {
    if on {
        "Crash damage on"
    } else if trucks > 1 {
        "Crash damage off, trucks repaired"
    } else {
        "Crash damage off, truck repaired"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(zone: u32, steps: u32, force: f64) -> Contact {
        Contact { zone, steps, force }
    }

    #[test]
    fn contacts_raise_the_level_and_dent_once_per_step() {
        let mut d = CrashDamage::new(2, true);
        let mut dents = Vec::new();
        let made = d.contacts(0, &[c(3, 2, 5000.0), c(12, 1, 40000.0)], |z, l| dents.push((z, l)));
        assert_eq!(made, 3);
        assert_eq!(dents, [(3, 1), (3, 1), (12, 3)]);
        assert!(d.damaged(0));
        assert!(!d.damaged(1));
    }

    #[test]
    fn a_stall_dents_at_most_six_steps_and_a_gentler_hit_keeps_the_level() {
        let mut d = CrashDamage::new(1, true);
        let mut n = 0;
        d.contacts(0, &[c(1, 100, 40000.0)], |_, _| n += 1);
        assert_eq!(n, MAX_STEPS_PER_FRAME);
        let code = d.code(0);
        d.contacts(0, &[c(1, 1, 10.0)], |_, _| {});
        assert_eq!(d.code(0), code);
    }

    #[test]
    fn the_switch_off_repairs_and_says_so() {
        let mut d = CrashDamage::new(3, true);
        d.contacts(1, &[c(2, 1, 100.0)], |_, _| {});
        let mut repaired = Vec::new();
        assert!(!d.toggle(|i| repaired.push(i)));
        assert_eq!(repaired, [0, 1, 2]);
        assert!(!d.damaged(1));
        assert_eq!(d.contacts(1, &[c(2, 1, 100.0)], |_, _| panic!("no dent while off")), 0);
        assert!(d.toggle(|_| {}));
        assert_eq!(
            [crash_damage_message(true, 8), crash_damage_message(false, 8), crash_damage_message(false, 1)],
            ["Crash damage on", "Crash damage off, trucks repaired", "Crash damage off, truck repaired"]
        );
    }

    #[test]
    fn adopting_a_code_dents_what_worsened_and_repairs_what_got_lighter() {
        let mut d = CrashDamage::new(1, true);
        let mut dents = Vec::new();
        let mut repairs = 0;
        // Zone 1 at level 3 and zone 4 at level 1.
        let code = (3 << 2) | (1 << 8);
        assert!(d.adopt(0, code, |z, l| dents.push((z, l)), || repairs += 1));
        assert_eq!(dents.len(), 2 * DENT_STEPS as usize);
        assert_eq!(repairs, 0);
        dents.clear();
        assert!(d.adopt(0, 3 << 2, |z, l| dents.push((z, l)), || repairs += 1));
        assert_eq!(repairs, 1);
        assert_eq!(dents, vec![(1, 3); DENT_STEPS as usize]);
        assert!(!d.adopt(0, 3 << 2, |_, _| {}, || {}));
    }
}
