//! What the party modes' runtimes share, ported from OpenMTM2 `src/game/extensions/party-common.js`: the common
//! runtime's parts (the time since the start, driving by point, the end), whether this machine follows the owner, and
//! small figures of a truck's state, placing a truck (`placeTruck`: Hockey's face-offs, Cops & Robbers' escapes) and the
//! ground the chase modes roam (`chaseField`: Tag, Cops & Robbers).
//!
//! The JS draws the chase modes' choices from `Math.random`; this port has no shared randomness, so a runtime that
//! draws keeps its own `PartyRandom`, seeded by the payload's `seed` (the race screen's draw) where it has one.

use crate::rumble_ai::{create_rumble_driver, RumbleDriver};
use crate::session::{Session, Truck};
use openphotex_sim::mtm2::Mtm2TruckState;

/// A blocker or a chase-mode truck stuck this long within 12 ft calls the helicopter (the session's headway watch).
pub const PATIENT_HEADWAY_S: f64 = 15.0;

/// A truck's velocity in the world's axes (`worldVelocity`).
pub fn world_velocity(s: &Mtm2TruckState) -> [f64; 3] {
    let (m, v) = (&s.matrix, &s.bvel);
    [m[0] * v[0] + m[1] * v[1] + m[2] * v[2], m[3] * v[0] + m[4] * v[1] + m[5] * v[2], m[6] * v[0] + m[7] * v[1] + m[8] * v[2]]
}

/// A truck's speed, ft/s (`speedOf`).
pub fn speed_of(s: &Mtm2TruckState) -> f64 {
    let v = &s.bvel;
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Every truck's own driver for driving by point (`commonRuntime`'s `extensionDriver`).
pub fn party_drivers(count: usize) -> Vec<RumbleDriver> {
    (0..count).map(|i| create_rumble_driver(0.5 + ((i as f64 * 0.37) % 0.3))).collect()
}

/// A truck the mode drives by point recovers as the player does (`driveByPoint`).
pub fn drive_by_point(t: &mut Truck) {
    t.recovery.player = true;
    t.recovery.autopilot = false;
}

/// Seconds since the countdown ended (`sinceStart`).
pub fn since_start(s: &Session) -> f64 {
    s.race.as_ref().map_or(0.0, |r| r.clock - r.start_time)
}

/// The race is over: every truck finished (`endRace`).
pub fn end_race(s: &mut Session) {
    if let Some(r) = s.race.as_mut() {
        r.over = true;
        for t in r.trucks.iter_mut() {
            t.finished = true;
        }
    }
}

/// Whether this machine follows the room owner's decisions (`following`).
pub fn following(s: &Session) -> bool {
    s.net_authority() == Some("follower")
}

/// A runtime's own draw in [0, 1) (mulberry32), for what the JS takes from `Math.random`.
#[derive(Debug, Clone)]
pub struct PartyRandom(u32);

impl PartyRandom {
    /// Seeded by the payload's `seed`, else a fixed one.
    pub fn of_payload(payload: &serde_json::Value) -> PartyRandom {
        PartyRandom(payload.get("seed").and_then(serde_json::Value::as_f64).map_or(0x9e37_79b9, |s| s as u32))
    }
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        (t ^ (t >> 14)) as f64 / 4_294_967_296.0
    }
}

/// A fresh driver of the same aggression (`resetDriver`).
pub fn reset_driver(d: &mut RumbleDriver) {
    *d = create_rumble_driver(d.aggression);
}

/// Truck `i` set down at `pos` facing `heading`, in Park, at rest, its helicopter, flight, exit and headway cleared,
/// its driver fresh (`placeTruck`).
pub fn place_truck(s: &mut Session, drivers: &mut [RumbleDriver], i: usize, pos: [f64; 3], heading: f64) {
    s.set_truck_down(i, pos, heading);
    if let Some(d) = drivers.get_mut(i) {
        reset_driver(d);
    }
}

/// The points of a course the chase modes roam round (`roamPoints`): each straight's ends, each arc's centre.
pub fn roam_points(course: &[openphotex_sim::mtm2::CourseSegment]) -> Vec<[f64; 2]> {
    use openphotex_sim::mtm2::CourseSegment;
    let mut out = Vec::new();
    for seg in course {
        match seg {
            CourseSegment::Straight(st) => {
                out.push([st.start[0], st.start[2]]);
                out.push([st.end[0], st.end[2]]);
            }
            CourseSegment::Arc(a) => out.push([a.centre[0], a.centre[2]]),
        }
    }
    out
}

/// Something a chase truck hides behind or drives round: a level box (whose place is read as it moves) or a wall.
#[derive(Debug, Clone, Copy)]
pub struct FieldCover {
    pub level_box: Option<usize>,
    pub cover: omc_rules::extensions::tag::Cover,
}

/// The ground the chase modes roam (`chaseField`): their rectangle, the covers on it, and the objects a truck would
/// rather not hit (the covers and every movable object, which moves with the object).
#[derive(Debug, Clone)]
pub struct ChaseField {
    pub rect: omc_rules::extensions::tag::Rect,
    pub covers: Vec<FieldCover>,
    pub avoid: Vec<FieldCover>,
}

/// The field from the session as it starts: `home` the start grid's middle (the trucks stand on it).
pub fn chase_field(s: &Session) -> ChaseField {
    use omc_rules::extensions::tag::{cover_of, cover_of_box, movable_of, roam_rect};
    let n = s.trucks.len().max(1) as f64;
    let home = [s.trucks.iter().map(|t| t.state.pos[0]).sum::<f64>() / n, s.trucks.iter().map(|t| t.state.pos[2]).sum::<f64>() / n];
    let (mut covers, mut avoid) = (Vec::new(), Vec::new());
    for (k, b) in s.level_boxes.iter().enumerate() {
        let cover = cover_of_box(b.pos, b.half, b.box_type);
        if let Some(c) = cover {
            covers.push(FieldCover { level_box: Some(k), cover: c });
        }
        if let (Some(m), None) = (movable_of(b.pos, b.half, b.mass, b.box_type), cover) {
            avoid.push(FieldCover { level_box: Some(k), cover: m });
        }
    }
    for w in s.wall_boxes() {
        // The init's wall `{ pos, size }`: its reach across and its height.
        if let Some(c) = cover_of(w.pos, (2.0 * w.half[0]).hypot(2.0 * w.half[2]) * 0.5, 2.0 * w.half[1]) {
            covers.push(FieldCover { level_box: None, cover: c });
        }
    }
    let mut all = covers.clone();
    all.extend(avoid);
    ChaseField { rect: roam_rect(&roam_points(&s.world.course), home, s.world.world_ft), covers, avoid: all }
}

impl ChaseField {
    /// The covers and the objects to avoid, each level box where it stands now.
    pub fn now(&self, s: &Session) -> (Vec<omc_rules::extensions::tag::Cover>, Vec<omc_rules::extensions::tag::Cover>) {
        let at = |c: &FieldCover| {
            let mut x = c.cover;
            if let Some(b) = c.level_box.and_then(|k| s.level_boxes.get(k)) {
                x.pos = b.pos;
            }
            x
        };
        (self.covers.iter().map(at).collect(), self.avoid.iter().map(at).collect())
    }
}

/// The ramps as the chase reads them (`env.ramps`, every ramp of the level).
pub fn chase_ramps(s: &Session) -> Vec<omc_rules::extensions::tag::RampInfo> {
    s.all_ramps().iter().map(|r| omc_rules::extensions::tag::RampInfo { pos: r.pos, fx: r.matrix[2], fz: r.matrix[8], length: r.length, height: r.height }).collect()
}

/// The water a chase truck keeps out of: the ground's level, none in Snow (the water is frozen).
pub fn chase_water(s: &Session) -> Option<f64> {
    use openphotex_sim::mtm2::Mtm2Ground;
    if s.world.ground.weather() == openphotex_sim::mtm2::weather::SNOW {
        None
    } else {
        s.world.ground.water_level_ft()
    }
}
