//! The simulation side of the extension modes, ported from OpenMTM2 `src/game/extensions/session-loader.js`
//! (docs/EXTENSIONS.md): the session offers lifecycle hooks and collision events; a mode's runtime owns its state, its
//! driving, its scoring and its public view. The pure rules are `omc_rules::extensions`.
//!
//! In an online room one machine decides: `authority` is "owner" on the room owner's machine, which runs the rules and
//! offers `net_state`, and "follower" on the others, which skip the rules' decisions and take the owner's state through
//! `apply_net`, in their own truck order. A follower becomes the owner when the room's owner leaves.
//!
//! A runtime is kept by the session and taken out of it while one of its `&mut` hooks runs, so the hook can be given
//! the whole session (the JS's `env`: the trucks, the race, the step, `watchHeadway`, `liftTo`).

pub mod combat_core;
pub mod combat_ground;
pub mod combat_session;
pub mod deathmatch_session;
pub mod freestyle;
pub mod loose_wheels_core;
pub mod loose_wheels_session;
pub mod cops_robbers;
pub mod hockey;
pub mod party_common;
pub mod race_rumble;
pub mod tag;

use crate::racer_recovery::Threat;
use crate::session::{Session, SessionError};
use serde_json::Value;

/// A mode's runtime: the hooks of docs/EXTENSIONS.md's pseudo-format, each optional but those the mode uses.
pub trait ExtensionRuntime: Send {
    /// The mode's id (`id`).
    fn id(&self) -> &'static str;
    /// Played on the track's own race: finishing runs the trucks on for their times, then `finish` (`keepsRace`).
    fn keeps_race(&self) -> bool {
        false
    }
    /// What the factory does to the trucks once the session is built (the JS's factory body).
    fn start(&mut self, _s: &mut Session) {}
    /// Whether truck `i` is held in Park after the countdown (`held`).
    fn held(&self, _s: &Session, _i: usize) -> bool {
        false
    }
    /// `Some(false)` refuses the Helicopter key (`heliAllowed`).
    fn heli_allowed(&self, _s: &Session, _i: usize) -> Option<bool> {
        None
    }
    /// Where the helicopter sets truck `i` down, or none for the course (`heliSpot`).
    fn heli_spot(&self, _s: &Session, _i: usize) -> Option<([f64; 3], f64)> {
        None
    }
    /// Once a step after the race tick, once the race has started (`tick`).
    fn tick(&mut self, _s: &mut Session) {}
    /// Drive computer truck `i`; false leaves it to the course's autopilot (`drive`).
    fn drive(&mut self, _s: &mut Session, _i: usize) -> bool {
        false
    }
    /// Two trucks' hulls met this step (`touch`).
    fn touch(&mut self, _s: &Session, _a: usize, _b: usize) {}
    /// Before truck `i`'s physics step (`afterTruckStep`, named for the controls it follows).
    fn after_truck_step(&mut self, _s: &mut Session, _i: usize) {}
    /// The mode's public state for the race screen, with its `mode` (`view`).
    fn view(&self, s: &Session, since: f64) -> Value;
    /// Truck `i`'s score (`score`).
    fn score(&self, _i: usize) -> f64 {
        0.0
    }
    /// The race is ended early or run out (`finish`).
    fn finish(&mut self, _s: &mut Session) {}
    /// The owner's state for the room (`netState`).
    fn net_state(&self, _s: &Session) -> Option<Value> {
        None
    }
    /// The owner's state, taken by a follower (`applyNet`).
    fn apply_net(&mut self, _s: &mut Session, _state: &Value) -> bool {
        false
    }
    /// A truck kept out of the race: no checkpoints, laps or place while it runs (`outOfRace`).
    fn out_of_race(&self, _i: usize) -> Option<bool> {
        None
    }
    /// A computer truck gets itself out of a jam (`selfRecovery`; the session's racer recovery already does).
    fn self_recovery(&self, _i: usize) -> bool {
        false
    }
    /// The trucks racer `i` minds (`threats`).
    fn threats(&self, _s: &Session, _i: usize) -> Option<Vec<Threat>> {
        None
    }
    /// The truck whose times truck `i`'s HUD shows (`timingTruck`).
    fn timing_truck(&self, i: usize) -> usize {
        i
    }
    /// The input's mode action for truck `i` (`action`): the mode's key or its menu's choices.
    fn action(&mut self, _s: &mut Session, _name: &str, _i: usize) {}
    /// The mode's own loose object, a level box (`specialBox`: Hockey's puck, Soccer's ball): every truck is tested
    /// against it whatever its distance, and the walls about it and `special_walls` are in the box pairs.
    fn special_box(&self) -> Option<usize> {
        None
    }
    /// Truck `i` moved the special box this step (`collideSpecial`, which compares the box's force before and after).
    fn special_touched(&mut self, _i: usize) {}
    /// Walls only the special box meets (`addSpecialWalls`: Soccer's `ballWalls`).
    fn special_walls(&self) -> &[openphotex_sim::mtm2::SimBox] {
        &[]
    }
    /// The wheels truck `i` has lost, which its own ground hides (`groundFor`: combat-ground.js), or none for the
    /// session's ground.
    fn lost_wheels(&self, _s: &Session, _i: usize) -> Option<[bool; 4]> {
        None
    }
    /// The state of the trucks this machine judges, in a mode that judges each where it is driven (`netOwn`: Combat,
    /// Deathmatch; Wheels damage's `wheelsOwn`).
    fn net_own(&self, _s: &Session) -> Option<Value> {
        None
    }
    /// Another machine's trucks' state, from its truck `from` (`applyNetOwn`).
    fn apply_net_own(&mut self, _s: &mut Session, _from: i64, _state: &Value) -> bool {
        false
    }
    /// The runtime itself, for the tests and the console's look inside (the JS's `debug`).
    fn debug(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }
}

/// Whether a payload's mode has a runtime here.
fn factory(mode: &str) -> Option<fn(&Value, usize) -> Box<dyn ExtensionRuntime>> {
    match mode {
        "race-rumble" => Some(|p, n| Box::new(race_rumble::create_rnr_runtime(p, n))),
        "hockey" | "soccer" => Some(|p, n| Box::new(hockey::create_hockey_runtime(p, n))),
        "tag" => Some(|p, n| Box::new(tag::create_tag_runtime(p, n))),
        "cops-robbers" => Some(|p, n| Box::new(cops_robbers::create_cnr_runtime(p, n))),
        "freestyle" => Some(|p, _| Box::new(freestyle::create_freestyle_runtime(p))),
        "combat" => Some(|p, n| Box::new(combat_session::create_combat_runtime(p, n))),
        "deathmatch" => Some(|p, n| Box::new(deathmatch_session::create_deathmatch_runtime(p, n))),
        _ => None,
    }
}

/// The JS file of a shipped mode whose runtime is not ported yet, for the refusal.
fn unported(mode: &str) -> &'static str {
    match mode {
        "combat" => "game/extensions/combat-session.js (Combat)",
        "deathmatch" => "game/extensions/deathmatch-session.js (Deathmatch)",
        "freestyle" => "game/extensions/freestyle-session.js (Freestyle)",
        _ => "game/extensions/session-loader.js (an unknown mode)",
    }
}

/// The physics model's rules as the extension wants them (`extensionSimRules`); most keep the race's.
pub fn extension_sim_rules(payload: Option<&Value>, rules: openphotex_sim::mtm2::Mtm2Rules) -> openphotex_sim::mtm2::Mtm2Rules {
    match payload.and_then(|p| p.get("mode")).and_then(Value::as_str) {
        Some("freestyle") => freestyle::freestyle_sim_rules(payload.expect("a payload"), rules),
        _ => rules,
    }
}

/// A runtime from a registered simulation payload for `count` trucks (`createExtensionSession`); a mode not ported is
/// refused by name.
pub fn create_extension_session(payload: &Value, count: usize) -> Result<Box<dyn ExtensionRuntime>, SessionError> {
    let mode = payload.get("mode").and_then(Value::as_str).unwrap_or("");
    match factory(mode) {
        Some(create) => Ok(create(payload, count)),
        None => Err(SessionError::NotPorted(unported(mode))),
    }
}

/// A mutator's runtime (docs/EXTENSIONS.md, "Mutators"; `createMutatorSession`): it rides on any race beside the mode,
/// at the hooks it has (`lost_wheels`, `touch`, `tick`, `after_truck_step`, `action`, `view`, `net_own`). Loose Wheels is
/// the one there is.
pub fn create_mutator_session(payload: Option<&Value>, count: usize) -> Option<Box<dyn ExtensionRuntime>> {
    match payload?.get("mode").and_then(Value::as_str) {
        Some("loose-wheels") => Some(Box::new(loose_wheels_session::create_loose_wheels_runtime(payload?, count))),
        _ => None,
    }
}

/// The trucks' ground on the rink, chosen before the trucks are made (`extensionSessionGround`: Hockey's
/// `rinkGround`, the frozen water as gravel); every other mode keeps the track's.
pub fn extension_rink_ground(payload: Option<&Value>) -> bool {
    payload.and_then(|p| p.get("mode")).and_then(Value::as_str) == Some("hockey")
}
