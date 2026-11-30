//! Cops & Robbers, ported from OpenMTM2 `src/game/extensions/cops-robbers.js` (docs/EXTENSIONS.md), after the MTM
//! community's rules (mtm2.com/~mtmg/cnr.php): one truck is the robber, the others are cops, on any track, for a set
//! number of minutes (20 by default). An addition, not in the game.
//!
//! A cop captures the robber by touching it while the robber cannot drive: off its wheels, or stuck (slower than
//! 3 ft/s for 3 s). After a capture the robber is carried off by the helicopter to a place at least 400 ft from every
//! cop and cannot be captured for 5 s. The robber may call the helicopter only from deep water. Each capture is 60
//! points to the cop who made it; the robber gains 1 point for each whole second free. Places go by points.
//!
//! Computer trucks: the robber runs and hides as Tag's free trucks do from It; the cops chase it as Tag's It chases.

use super::net_wire::{by_vehicle, from_vehicles, local_index, vehicle_index};
use serde_json::{json, Value};

pub const DEFAULT_CNR_MINUTES: u32 = 20;
/// The robber's arrow and label, and the cops' labels.
pub const ROBBER_COLOUR: &str = "#ff4436";
pub const COP_COLOUR: &str = "#3f8cff";
pub const ROBBER_NAME: &str = "Robber";
pub const COP_NAME: &str = "Cop";
/// A truck whose up axis has less than this upward share is off its wheels.
pub const OFF_WHEELS_UP: f64 = 0.5;
/// Slower than this for this long, and the robber is stuck.
pub const STUCK_FT_S: f64 = 3.0;
pub const STUCK_S: f64 = 3.0;
/// After a capture: the robber is set down this far from every cop, and is safe this long.
pub const ESCAPE_FT: f64 = 400.0;
pub const GRACE_S: f64 = 5.0;
/// Points for a capture, and for each whole second the robber is free.
pub const CAPTURE_POINTS: f64 = 60.0;
pub const FREE_PS: f64 = 1.0;
/// The cops are held this long after the countdown while the robber gets away.
pub const COPS_HOLD_S: f64 = 5.0;

/// A game (`createCnr`).
#[derive(Debug, Clone, PartialEq)]
pub struct Cnr {
    pub robber: usize,
    pub points: Vec<f64>,
    pub captures: Vec<f64>,
    /// The robber's whole-second accumulator, and how long it has been slow.
    pub second: f64,
    pub slow: f64,
    /// The robber cannot be captured until this time (seconds since the countdown ended).
    pub safe_until: f64,
    /// The last capture (by the cop who made it) and how many there have been.
    pub event: Option<i64>,
    pub events: u32,
}

/// A game among `count` trucks, the robber picked by `random` (`createCnr`).
pub fn create_cnr(count: usize, random: &mut dyn FnMut() -> f64) -> Cnr {
    Cnr {
        robber: ((random() * count as f64).floor() as usize).min(count.saturating_sub(1)),
        points: vec![0.0; count],
        captures: vec![0.0; count],
        second: 0.0,
        slow: 0.0,
        safe_until: COPS_HOLD_S,
        event: None,
        events: 0,
    }
}

/// The capture event's JSON (`{ kind: "capture", by }`).
pub fn capture_value(by: Option<i64>) -> Value {
    by.map_or(Value::Null, |by| json!({ "kind": "capture", "by": by }))
}

/// Whether a truck is off its wheels: `up` its up axis's world y (`offWheels`).
pub fn off_wheels(up: f64) -> bool {
    up < OFF_WHEELS_UP
}

/// One step once the countdown has ended (`cnrStep`): the robber's `up` and `speed`. Returns the capturing cop.
pub fn cnr_step(g: &mut Cnr, clock: f64, dt: f64, touches: &[(usize, usize)], up: f64, speed: f64) -> Option<usize> {
    g.slow = if speed < STUCK_FT_S { g.slow + dt } else { 0.0 };
    if clock >= g.safe_until {
        g.second += dt;
        let ticks = (g.second + 1e-9).floor();
        if ticks > 0.0 {
            g.second -= ticks;
            g.points[g.robber] += FREE_PS * ticks;
        }
    }
    if clock < g.safe_until {
        return None;
    }
    if !(off_wheels(up) || g.slow >= STUCK_S) {
        return None;
    }
    for &(a, b) in touches {
        let cop = if a == g.robber {
            b
        } else if b == g.robber {
            a
        } else {
            continue;
        };
        g.captures[cop] += 1.0;
        g.points[cop] += CAPTURE_POINTS;
        g.event = Some(cop as i64);
        g.events += 1;
        g.safe_until = clock + GRACE_S;
        g.slow = 0.0;
        return Some(cop);
    }
    None
}

/// The cops are held after the countdown while the robber gets away (`cnrHeld`).
pub fn cnr_held(g: &Cnr, i: usize, clock: f64) -> bool {
    i != g.robber && clock < COPS_HOLD_S
}

/// Whether truck `i` may call the helicopter: a cop always, the robber only from deep water (`cnrHeliAllowed`).
pub fn cnr_heli_allowed(g: &Cnr, i: usize, in_water: bool) -> bool {
    i != g.robber || in_water
}

/// Each truck's place: the most points first, ties by entry order (`cnrPlaces`).
pub fn cnr_places(g: &Cnr) -> Vec<u32> {
    super::tag::points_places(&g.points)
}

/// Where the robber is set down after a capture: the first candidate at least `ESCAPE_FT` from every cop, else the one
/// farthest from the nearest cop (`escapeSpot`).
pub fn escape_spot(candidates: &[[f64; 3]], cops: &[[f64; 3]]) -> Option<[f64; 3]> {
    let (mut best, mut best_d) = (None, -1.0);
    for c in candidates {
        let d = cops.iter().map(|p| (p[0] - c[0]).hypot(p[2] - c[2])).fold(f64::INFINITY, f64::min);
        if d >= ESCAPE_FT {
            return Some(*c);
        }
        if d > best_d {
            best_d = d;
            best = Some(*c);
        }
    }
    best
}

// ---- Over the network (docs/EXTENSIONS.md) ----

fn num(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn list(v: Option<&Value>) -> Vec<Value> {
    v.and_then(Value::as_array).cloned().unwrap_or_default()
}

fn with_by(e: Option<&Value>, f: &dyn Fn(i64) -> i64) -> Value {
    match e.filter(|e| e.is_object()) {
        Some(e) => {
            let mut o = e.as_object().cloned().unwrap_or_default();
            o.insert("by".into(), Value::from(f(num(e.get("by")) as i64)));
            Value::Object(o)
        }
        None => Value::Null,
    }
}

/// `cnrToWire`.
pub fn cnr_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let v = |i: i64| vehicle_index(i, vehicle_of) as i64;
    json!({
        "robber": v(num(s.get("robber")) as i64), "points": by_vehicle(&list(s.get("points")), vehicle_of), "captures": by_vehicle(&list(s.get("captures")), vehicle_of),
        "safeUntil": s.get("safeUntil").cloned().unwrap_or(Value::Null), "events": s.get("events").cloned().unwrap_or(Value::Null),
        "over": s.get("over").and_then(Value::as_bool).unwrap_or(false), "resets": num(s.get("resets")).trunc() as i64,
        "spot": s.get("spot").cloned().unwrap_or(Value::Null), "event": with_by(s.get("event"), &v),
    })
}

/// `cnrFromWire`.
pub fn cnr_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let i = |v: i64| if v <= 0 { -1 } else { local_index(v as u32, local_of) };
    json!({
        "robber": i(num(d.get("robber")) as i64).max(0), "points": from_vehicles(d.get("points"), local_of, count, Value::from(0)),
        "captures": from_vehicles(d.get("captures"), local_of, count, Value::from(0)), "safeUntil": num(d.get("safeUntil")),
        "events": num(d.get("events")).trunc() as i64, "over": d.get("over").and_then(Value::as_bool).unwrap_or(false),
        "resets": num(d.get("resets")).trunc() as i64, "spot": d.get("spot").cloned().unwrap_or(Value::Null), "event": with_by(d.get("event"), &i),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/party-modes.test.mjs "Cops & Robbers: a capture needs the robber off its wheels or stuck, and a cop's touch"
    #[test]
    fn a_capture_needs_the_robber_helpless_and_a_cop_s_touch() {
        let mut g = create_cnr(3, &mut || 0.5);
        assert_eq!(g.robber, 1);
        assert!(cnr_held(&g, 0, 1.0) && !cnr_held(&g, 1, 1.0));
        assert_eq!(cnr_step(&mut g, 6.0, 1.0, &[(0, 1)], 1.0, 40.0), None);
        assert!(off_wheels(0.2) && !off_wheels(0.9));
        assert_eq!(cnr_step(&mut g, 7.0, 0.1, &[(1, 2)], 0.1, 0.0), Some(2));
        assert_eq!(capture_value(g.event), json!({ "kind": "capture", "by": 2 }));
        assert_eq!(g.points[2], CAPTURE_POINTS);
        assert_eq!(cnr_step(&mut g, 7.0 + GRACE_S - 0.5, 0.1, &[(0, 1)], 0.1, 0.0), None, "safe for a while after a capture");
        let mut h = create_cnr(2, &mut || 0.0);
        let mut t = 6.0;
        while t < 6.0 + STUCK_S + 0.05 {
            cnr_step(&mut h, t, 0.1, &[], 1.0, 1.0);
            t += 0.1;
        }
        assert_eq!(cnr_step(&mut h, 10.0, 0.1, &[(1, 0)], 1.0, 1.0), Some(1));
        assert_eq!(cnr_places(&g)[2], 1);
    }

    // tests/party-modes.test.mjs "Cops & Robbers: the robber scores its free seconds, calls the helicopter only from deep
    // water, and escapes far"
    #[test]
    fn the_robber_scores_calls_from_water_and_escapes_far() {
        let mut g = create_cnr(2, &mut || 0.0);
        cnr_step(&mut g, 5.0, 3.0, &[], 1.0, 50.0);
        assert_eq!(g.points[0], 3.0);
        assert!(cnr_heli_allowed(&g, 1, false));
        assert!(!cnr_heli_allowed(&g, 0, false) && cnr_heli_allowed(&g, 0, true));
        assert_eq!(escape_spot(&[[0.0; 3], [500.0, 0.0, 0.0], [900.0, 0.0, 0.0]], &[[100.0, 0.0, 0.0]]), Some([500.0, 0.0, 0.0]));
        assert_eq!(escape_spot(&[[0.0; 3], [200.0, 0.0, 0.0]], &[[50.0, 0.0, 0.0]]), Some([200.0, 0.0, 0.0]));
    }

    // tests/net-extension.test.mjs "Cops & Robbers: the robber, points, captures and the set-down spot reach another
    // machine in its order"
    #[test]
    fn the_state_reaches_another_machine_in_its_order() {
        let (owner, follower) = ([3u32, 1, 2], [1u32, 2, 3]);
        let state = json!({
            "robber": 2, "points": [60, 0, 15], "captures": [1, 0, 0], "safeUntil": 12.5, "events": 1, "over": false, "resets": 1,
            "spot": { "pos": [10, 0, 20], "heading": 1 }, "event": { "kind": "capture", "by": 0 },
        });
        let wire: Value = serde_json::from_str(&cnr_to_wire(&state, &|i| owner[i]).to_string()).unwrap();
        let got = cnr_from_wire(&wire, &|v| follower.iter().position(|&x| x == v), 3);
        let at = |v: u32| follower.iter().position(|&x| x == v).unwrap();
        assert_eq!(got["robber"], json!(at(2)));
        assert_eq!(got["points"][at(3)], json!(60));
        assert_eq!(got["points"][at(2)], json!(15));
        assert_eq!(got["captures"][at(3)], json!(1));
        assert_eq!(got["event"]["by"], json!(at(3)));
        assert_eq!((got["safeUntil"].clone(), got["resets"].clone(), got["spot"]["pos"].clone()), (json!(12.5), json!(1), json!([10, 0, 20])));
    }
}
