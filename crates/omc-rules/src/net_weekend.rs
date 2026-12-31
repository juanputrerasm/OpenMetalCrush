//! A drag weekend in an online room, ported from OpenMTM2 `src/game/events/net-weekend.js` (its docs/MULTIPLAYER.md
//! "Drag weekends"; the cases from `tests/net-weekend.test.mjs`): the event of [`crate::drag_event`] with the room's
//! members among its drivers. A round's pairings are run at once, as one race of the room: every machine drives its own
//! truck and shows its own pass, and a computer truck is driven by the machine of the person it races, as Community
//! Patch 4 beta 0.56 does (OpenMTM2 docs/CP4_056_FEATURES.md 8.1; its author provided no source code). A pairing of two
//! computer trucks is simulated.
//!
//! The state is plain data the room's owner keeps in the room's settings (`settings.weekend`), so every member shows it
//! and the next owner goes on with it. Players of OpenMTM2 and of this game share rooms: its JSON is the same in both.

use crate::drag_event::{
    choose_lane_of, chooser_of, close_qualifying, create_drag_event, forfeit_pairing, record_pass_of, simulate_others, stage_depth, DragEvent, FieldEntry, How, PassTime, Personality, Phase, QualifyPass, Strip,
    MAX_FIELD, MIN_FIELD,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// The fields the owner may choose: people only, or computer trucks up to that many.
pub const WEEKEND_FILLS: [usize; 4] = [0, 4, 8, 16];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeatKind {
    Qualify,
    Pairing,
}

/// The round being run. `seats[v - 1]` is the driver in vehicle v, `pairs` the round's pairings that are run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heat {
    pub id: u32,
    pub kind: HeatKind,
    pub seats: Vec<usize>,
    pub pairs: Vec<usize>,
}

impl Heat {
    /// The vehicle a driver is in this round, 0 for none.
    pub fn vehicle(&self, driver: usize) -> u32 {
        self.seats.iter().position(|&d| d == driver).map_or(0, |k| k as u32 + 1)
    }
}

/// A room's `settings.weekend`. With no event it is one chosen, not begun.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetWeekend {
    /// How many trucks the computer fills the field to (0: people only).
    pub fill: usize,
    #[serde(default = "one")]
    pub laps: u32,
    #[serde(default)]
    pub n: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<DragEvent>,
    /// The member id of each of the event's drivers, `None` for a computer driver.
    #[serde(default)]
    pub members: Vec<Option<u32>>,
    #[serde(default)]
    pub heat: Option<Heat>,
}

fn one() -> u32 {
    1
}

impl NetWeekend {
    /// One chosen for the room, not begun (`{ fill }`).
    pub fn chosen(fill: usize) -> NetWeekend {
        NetWeekend { fill, laps: 1, n: 0, event: None, members: Vec::new(), heat: None }
    }

    /// The room's setting: `None` for none (`{}`), and for one that is not whole.
    pub fn from_value(v: &Value) -> Option<NetWeekend> {
        v.get("fill").filter(|f| f.is_u64())?;
        let w: NetWeekend = serde_json::from_value(v.clone()).ok()?;
        w.sound().then_some(w)
    }

    /// The indexes another machine sent all lead somewhere.
    fn sound(&self) -> bool {
        let Some(e) = &self.event else { return true };
        let n = e.drivers.len();
        let round = e.bracket.get(e.round);
        let whole = |p: &crate::drag_event::PairEntry| p.drivers.iter().flatten().all(|&d| d < n) && p.lanes.is_none_or(|l| l[0] < 2 && l[1] < 2) && p.winner.is_none_or(|w| w < 2);
        self.members.len() == n
            && round.is_some()
            && e.winner.is_none_or(|w| w < n)
            && (e.phase != Phase::Done || e.winner.is_some())
            && e.bracket.iter().flatten().all(whole)
            && (e.phase != Phase::Bracket || round.is_some_and(|r| r.iter().all(|p| p.over || p.drivers.iter().all(|d| d.is_some()))))
            && self.heat.as_ref().is_none_or(|h| h.seats.iter().all(|&s| s < n) && h.pairs.iter().all(|&p| round.is_some_and(|r| p < r.len())) && (h.kind == HeatKind::Qualify || h.pairs.iter().all(|&p| round.is_some_and(|r| r[p].drivers.iter().all(|d| d.is_some())))))
    }

    /// The room's setting to send, its numbers to four places: the state is small on the wire (a text frame holds 8192
    /// characters).
    pub fn to_value(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        tidy(&mut v);
        v
    }

    pub fn running(&self) -> bool {
        self.event.is_some()
    }

    /// The driver a member is.
    pub fn driver_of(&self, member: u32) -> Option<usize> {
        self.members.iter().position(|m| *m == Some(member))
    }
}

fn tidy(v: &mut Value) {
    match v {
        Value::Number(n) if n.is_f64() => {
            if let Some(f) = n.as_f64() {
                *v = Value::from((f * 1e4).round() / 1e4);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(tidy),
        Value::Object(m) => m.values_mut().for_each(tidy),
        _ => {}
    }
}

/// How many drivers a weekend of `people` has.
pub fn weekend_field(people: usize, fill: usize) -> usize {
    people.max(fill).min(MAX_FIELD)
}

/// A player of the room, for the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekendPlayer {
    pub id: u32,
    pub name: String,
    pub truck: String,
}

fn pick(n: usize, random: &mut dyn FnMut() -> f64) -> usize {
    ((random() * n as f64).floor() as usize).min(n.saturating_sub(1))
}

/// A weekend of the room's `players`, filled to `fill` with computer drivers in trucks drawn from `trucks` (files).
/// `names`: the Computer drivers' names.
pub fn create_net_weekend(strip: Strip, players: &[WeekendPlayer], fill: usize, laps: u32, trucks: &[String], names: &[String], random: &mut dyn FnMut() -> f64) -> Result<NetWeekend, String> {
    let people = &players[..players.len().min(MAX_FIELD)];
    let size = weekend_field(people.len(), if trucks.is_empty() { 0 } else { fill });
    if size < MIN_FIELD {
        return Err("A drag weekend needs at least two trucks.".into());
    }
    let mut others: Vec<&String> = trucks.iter().filter(|t| !people.iter().any(|p| p.truck == **t)).collect();
    for i in (1..others.len()).rev() {
        others.swap(i, pick(i + 1, random));
    }
    let mut field: Vec<FieldEntry> = people.iter().map(|p| FieldEntry { name: p.name.clone(), truck: p.truck.clone(), player: true, personality: None }).collect();
    let mut i = 0;
    while field.len() < size {
        let name = if names.is_empty() { format!("Computer {}", i + 1) } else { format!("{}{}", names[i % names.len()], if i >= names.len() { " II" } else { "" }) };
        let truck = if others.is_empty() { trucks[i % trucks.len()].clone() } else { others[i % others.len()].clone() };
        field.push(FieldEntry { name, truck, player: false, personality: Some(Personality::ALL[pick(Personality::ALL.len(), random)]) });
        i += 1;
    }
    let members = (0..field.len()).map(|i| people.get(i).map(|p| p.id)).collect();
    Ok(NetWeekend { fill, laps, n: 0, event: Some(create_drag_event(strip, &field)?), members, heat: None })
}

/// One of the round's pairings not settled yet. `chooser`: the driver who picks the lane, `None` once picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPairing {
    pub pair: usize,
    pub drivers: [usize; 2],
    pub lanes: Option<[usize; 2]>,
    pub chooser: Option<usize>,
}

pub fn open_pairings(w: &NetWeekend) -> Vec<OpenPairing> {
    let Some(event) = w.event.as_ref().filter(|e| e.phase == Phase::Bracket) else { return Vec::new() };
    event.bracket[event.round]
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.over)
        .filter_map(|(pair, e)| {
            let drivers = [e.drivers[0]?, e.drivers[1]?];
            Some(OpenPairing { pair, drivers, lanes: e.lanes, chooser: if e.lanes.is_some() { None } else { Some(drivers[chooser_of(event, e)]) } })
        })
        .collect()
}

/// The drivers who race next: everybody in qualifying, then those of the round's open pairings. People only.
pub fn next_racers(w: &NetWeekend) -> Vec<usize> {
    let drivers: Vec<usize> = match w.event.as_ref().map(|e| e.phase) {
        Some(Phase::Qualifying) => (0..w.members.len()).collect(),
        _ => open_pairings(w).iter().flat_map(|p| p.drivers).collect(),
    };
    drivers.into_iter().filter(|&i| w.members[i].is_some()).collect()
}

/// Whether a member picks the lane of their next pass: anybody in qualifying, the better seed in a pairing.
pub fn picks_lane(w: &NetWeekend, member: u32) -> bool {
    let Some(me) = w.driver_of(member) else { return false };
    w.event.as_ref().is_some_and(|e| e.phase == Phase::Qualifying) || open_pairings(w).iter().any(|p| p.chooser == Some(me))
}

/// Settle what needs no pass: the pairings whose people have left (`present`: the room's member ids) and those of two
/// computer drivers.
fn settle_rest(w: &mut NetWeekend, present: &HashSet<u32>, random: &mut dyn FnMut() -> f64) {
    loop {
        let open = open_pairings(w);
        let members = w.members.clone();
        let Some(event) = w.event.as_mut().filter(|e| e.phase == Phase::Bracket) else { return };
        let round = event.round;
        for p in open {
            if event.round != round {
                break;
            }
            let left = p.drivers.map(|i| members[i].is_some_and(|m| !present.contains(&m)));
            // Both have left: the better seed goes on, to be passed by in the next round.
            if left[0] || left[1] {
                let winner = if left[0] && left[1] { chooser_of(event, &event.bracket[round][p.pair]) } else { usize::from(left[0]) };
                forfeit_pairing(event, p.pair, winner, random);
            }
        }
        if event.round == round && event.phase == Phase::Bracket {
            simulate_others(event, random);
        }
        if event.round == round {
            return;
        }
    }
}

/// A computer truck of a round: driven by the machine of `owner`, the member it races.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundComputer {
    pub name: String,
    pub truck: String,
    pub owner: u32,
}

/// The room's start for a round: `racers` (member ids) are vehicles 1 up, `computers` the vehicles after them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundStart {
    pub racers: Vec<u32>,
    pub computers: Vec<RoundComputer>,
}

/// The next round (the owner's): the weekend with its `heat`, and the room's start. `lanes`: each member's lane, for
/// those who pick. The start is `None` when nothing is left to run.
pub fn arm_round(before: &NetWeekend, present: &HashSet<u32>, lanes: &HashMap<u32, i32>, random: &mut dyn FnMut() -> f64) -> (NetWeekend, Option<RoundStart>) {
    let mut w = before.clone();
    settle_rest(&mut w, present, random);
    w.heat = None;
    let open = open_pairings(&w);
    let members = w.members.clone();
    let Some(event) = w.event.as_mut().filter(|e| e.phase != Phase::Done) else { return (w, None) };
    let (mut racers, mut computers, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
    let kind = if event.phase == Phase::Qualifying { HeatKind::Qualify } else { HeatKind::Pairing };
    if kind == HeatKind::Qualify {
        racers.extend((0..members.len()).filter(|&i| members[i].is_some_and(|m| present.contains(&m))));
    } else {
        for p in &open {
            if let Some(c) = p.chooser {
                let lane = members[c].and_then(|m| lanes.get(&m)).copied();
                choose_lane_of(event, usize::from(lane == Some(1)), p.pair);
            }
            pairs.push(p.pair);
            for i in p.drivers {
                if members[i].is_some() { racers.push(i) } else { computers.push(i) }
            }
        }
    }
    let rival_of = |i: usize| open.iter().find(|p| p.drivers.contains(&i)).and_then(|p| members[if p.drivers[0] == i { p.drivers[1] } else { p.drivers[0] }]).unwrap_or(0);
    let start = RoundStart {
        racers: racers.iter().filter_map(|&i| members[i]).collect(),
        computers: computers.iter().map(|&i| RoundComputer { name: event.drivers[i].name.clone(), truck: event.drivers[i].truck.clone(), owner: rival_of(i) }).collect(),
    };
    w.n += 1;
    w.heat = Some(Heat { id: w.n, kind, seats: racers.into_iter().chain(computers).collect(), pairs });
    (w, Some(start))
}

/// What a vehicle made of its pass (a `pass` race event): its elapsed time, its code from 95 up, its lane, and the pace
/// truck's time beside it in qualifying.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RoundPass {
    pub et: Option<f64>,
    pub code: Option<u32>,
    pub lane: Option<usize>,
    pub pace: Option<f64>,
}

/// The round is over (the owner's): what each vehicle made of its pass. One without an entry left the race: out. Returns
/// the weekend with the round taken in and nothing running.
pub fn take_round(before: &NetWeekend, passes: &HashMap<u32, RoundPass>, present: &HashSet<u32>, random: &mut dyn FnMut() -> f64) -> NetWeekend {
    let mut w = before.clone();
    let members = w.members.clone();
    let (Some(heat), Some(event)) = (w.heat.take(), w.event.as_mut()) else { return w };
    let of = |driver: usize| passes.get(&heat.vehicle(driver)).copied();
    if heat.kind == HeatKind::Qualify && event.phase == Phase::Qualifying {
        let pace = heat.seats.iter().filter_map(|&i| of(i)?.pace).find(|et| *et > 0.0);
        let list: Vec<Option<QualifyPass>> = (0..members.len())
            .map(|i| {
                let p = of(i);
                Some(QualifyPass { et: p.and_then(|p| p.et), out: p.is_none_or(|p| p.code.unwrap_or(0) != 0), lane: p.and_then(|p| p.lane) })
            })
            .collect();
        let _ = close_qualifying(event, &list, pace, random);
    } else if heat.kind == HeatKind::Pairing && event.phase == Phase::Bracket {
        let round = event.round;
        for &pair in &heat.pairs {
            if event.round != round || event.phase != Phase::Bracket || event.bracket[round][pair].over {
                continue;
            }
            let [Some(a), Some(b)] = event.bracket[round][pair].drivers else { continue };
            let got = [of(a), of(b)];
            // A computer truck goes when the person it raced left: it is not out, the person is.
            let result = |slot: usize, driver: usize| match got[slot] {
                Some(r) => Some(PassTime { et: r.et, code: r.code }),
                None if members[driver].is_none() && got[1 - slot].is_none() => Some(PassTime::default()),
                None => None,
            };
            record_pass_of(event, pair, [result(0, a), result(1, b)], random, How::Driven);
        }
    }
    settle_rest(&mut w, present, random);
    w
}

/// A truck of the pass a machine shows. `vehicle` is the room's number, 0 for the pace truck; `slot` its lane; `remote`
/// one another machine drives.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundEntrant {
    pub name: String,
    pub truck: String,
    pub vehicle: u32,
    pub slot: usize,
    pub driver: Option<usize>,
    pub computer: bool,
    pub player: bool,
    pub member: Option<u32>,
    pub launch: Option<f64>,
    pub stage_depth: Option<f64>,
    pub remote: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundView {
    /// This machine's player is in it; else it is watched.
    pub racing: bool,
    pub qualifying: bool,
    /// The player first.
    pub entrants: Vec<RoundEntrant>,
}

/// Who a machine shows in the round being run: a racer sees their own pass and drives the computer truck beside them;
/// `watch` (a pairing) is what one who does not race looks at. In qualifying the pace truck runs beside a racer, on their
/// own machine only, when the field has computer drivers: its time is the baseline. `None` when there is nothing to show.
pub fn round_entrants(w: &NetWeekend, me: u32, lane: usize, watch: Option<usize>) -> Option<RoundView> {
    let (event, heat) = (w.event.as_ref()?, w.heat.as_ref()?);
    let me = w.driver_of(me);
    let entrant = |driver: usize, slot: usize, launch: Option<f64>, remote: bool| {
        let d = &event.drivers[driver];
        let computer = w.members[driver].is_none();
        RoundEntrant {
            name: d.name.clone(),
            truck: d.truck.clone(),
            vehicle: heat.vehicle(driver),
            slot,
            driver: Some(driver),
            computer,
            player: Some(driver) == me,
            member: w.members[driver],
            launch: computer.then(|| launch.unwrap_or(0.0)),
            stage_depth: if computer { stage_depth(d.personality) } else { None },
            remote,
        }
    };
    if heat.kind == HeatKind::Qualify {
        let driver = me.filter(|d| heat.seats.contains(d))?;
        let lane = lane.min(1);
        let mut entrants = vec![entrant(driver, lane, None, false)];
        if let Some(p) = w.members.iter().position(|m| m.is_none()) {
            entrants.push(RoundEntrant { name: "Pace".into(), truck: event.drivers[p].truck.clone(), vehicle: 0, slot: 1 - lane, driver: None, computer: true, player: false, member: None, launch: Some(0.0), stage_depth: None, remote: false });
        }
        return Some(RoundView { racing: true, qualifying: true, entrants });
    }
    let round = &event.bracket[event.round];
    let mine = me.and_then(|me| heat.pairs.iter().copied().find(|&p| round[p].drivers.contains(&Some(me))));
    let pair = mine.or(watch.filter(|p| heat.pairs.contains(p)))?;
    let (entry, racing) = (&round[pair], mine.is_some());
    let (lanes, launch) = (entry.lanes?, entry.launch.unwrap_or([None, None]));
    let mut entrants = Vec::with_capacity(2);
    for slot in 0..2 {
        let driver = entry.drivers[slot]?;
        let here = racing && (Some(driver) == me || w.members[driver].is_none());
        entrants.push(entrant(driver, lanes[slot], launch[slot], !here));
    }
    entrants.sort_by_key(|e| !e.player);
    Some(RoundView { racing, qualifying: false, entrants })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded(mut s: u64) -> impl FnMut() -> f64 {
        move || {
            s = s * 16807 % 2147483647;
            (s - 1) as f64 / 2147483646.0
        }
    }
    fn people(n: u32) -> Vec<WeekendPlayer> {
        (0..n).map(|i| WeekendPlayer { id: 11 + i, name: format!("Player {}", i + 1), truck: format!("P{i}.TRK") }).collect()
    }
    fn weekend_of(n: u32, fill: usize) -> NetWeekend {
        let trucks: Vec<String> = (0..20).map(|i| format!("CPU{i}.TRK")).collect();
        let strip = Strip { file: "DRAG.SIT".into(), name: "The Strip".into() };
        create_net_weekend(strip, &people(n), fill, 1, &trucks, &["Bob".into(), "Sue".into()], &mut seeded(7)).unwrap()
    }
    fn all(n: u32) -> HashSet<u32> {
        (0..n).map(|i| 11 + i).collect()
    }
    fn event(w: &NetWeekend) -> &DragEvent {
        w.event.as_ref().unwrap()
    }
    /// Run a round: `et(driver)` is what each driver's truck makes of it.
    fn run(w: &NetWeekend, present: &HashSet<u32>, et: impl Fn(usize) -> f64, random: &mut dyn FnMut() -> f64) -> (NetWeekend, Option<RoundStart>, NetWeekend) {
        let (armed, start) = arm_round(w, present, &HashMap::new(), random);
        let Some(heat) = armed.heat.clone().filter(|_| start.is_some()) else { return (armed.clone(), start, armed) };
        let passes = heat.seats.iter().enumerate().map(|(k, &d)| (k as u32 + 1, RoundPass { et: Some(et(d)), code: None, lane: Some(0), pace: Some(9.0) })).collect();
        // As the next machine reads it from the room.
        let read = NetWeekend::from_value(&armed.to_value()).expect("a whole weekend");
        let next = take_round(&read, &passes, present, random);
        (armed, start, next)
    }

    #[test]
    fn eight_people_seven_passes_in_three_rounds_all_of_a_round_at_once() {
        let (mut random, present) = (seeded(3), all(8));
        let et = |i: usize| 8.0 + i as f64 / 10.0;
        let (_, start, mut w) = run(&weekend_of(8, 0), &present, et, &mut random);
        let start = start.unwrap();
        assert_eq!(start.racers, (11..19).collect::<Vec<_>>());
        assert!(start.computers.is_empty());
        assert_eq!(event(&w).drivers.iter().map(|d| d.seed.unwrap()).collect::<Vec<_>>(), (1..9).collect::<Vec<_>>());
        let mut sizes = Vec::new();
        while event(&w).phase != Phase::Done {
            let (armed, _, next) = run(&w, &present, et, &mut random);
            sizes.push(armed.heat.unwrap().pairs.len());
            w = next;
        }
        assert_eq!(sizes, [4, 2, 1]);
        assert_eq!(event(&w).winner, Some(0));
        assert!(NetWeekend::from_value(&w.to_value()).is_some());
    }

    #[test]
    fn computer_trucks_fill_the_field_each_driven_by_its_rivals_machine() {
        let (mut random, present) = (seeded(5), all(3));
        let first = weekend_of(3, 16);
        assert_eq!(event(&first).drivers.len(), 16);
        assert_eq!(first.members[..4], [Some(11), Some(12), Some(13), None]);
        let (_, _, mut w) = run(&first, &present, |_| 9.5, &mut random);
        let mut rounds = 0;
        while event(&w).phase != Phase::Done {
            assert!(rounds < 20);
            rounds += 1;
            let (armed, start, next) = run(&w, &present, |i| 8.0 + i as f64 / 10.0, &mut random);
            if let Some(start) = start {
                assert!(start.computers.iter().all(|c| start.racers.contains(&c.owner)), "driven by a racer");
                for &p in &armed.heat.as_ref().unwrap().pairs {
                    let entry = &event(&armed).bracket[event(&armed).round][p];
                    assert!(entry.drivers.iter().flatten().any(|&i| armed.members[i].is_some()), "a pass has a person in it");
                    assert_eq!(entry.lanes.unwrap().iter().sum::<usize>(), 1);
                }
                assert!(serde_json::json!({ "type": "settings", "id": 99999, "weekend": armed.to_value() }).to_string().len() < 8192);
            }
            w = next;
        }
        assert!(event(&w).winner.is_some());
    }

    #[test]
    fn each_machine_shows_its_own_pass_and_one_who_is_out_watches() {
        let (mut random, present) = (seeded(5), all(2));
        let (armed, _, w) = run(&weekend_of(2, 4), &present, |i| 9.0 + i as f64 / 10.0, &mut random);
        let v = round_entrants(&armed, 12, 1, None).unwrap();
        assert_eq!(v.entrants.iter().map(|e| (e.name.as_str(), e.slot, e.vehicle, e.remote)).collect::<Vec<_>>(), [("Player 2", 1, 2, false), ("Pace", 0, 0, false)]);
        assert_eq!(round_entrants(&armed, 99, 0, None), None);
        let (next, _) = arm_round(&w, &present, &HashMap::from([(11, 1), (12, 1)]), &mut random);
        let pair = next.heat.as_ref().unwrap().pairs.iter().copied().find(|&p| event(&next).bracket[0][p].drivers.contains(&Some(0))).unwrap();
        let mine = round_entrants(&next, 11, 0, None).unwrap();
        assert!(mine.racing && mine.entrants[0].player);
        let watched = round_entrants(&next, 99, 0, Some(pair)).unwrap();
        assert!(!watched.racing && watched.entrants.iter().all(|e| e.remote && !e.player));
    }

    #[test]
    fn the_better_seed_picks_the_lane_and_qualifying_lets_everybody() {
        let (present, first) = (all(2), weekend_of(2, 0));
        assert!(picks_lane(&first, 11) && picks_lane(&first, 12));
        let (_, _, w) = run(&first, &present, |i| 9.0 - i as f64, &mut seeded(2));
        assert_eq!([picks_lane(&w, 11), picks_lane(&w, 12)], [false, true], "Player 2 was quicker");
        let (armed, _) = arm_round(&w, &present, &HashMap::from([(12, 1)]), &mut seeded(2));
        let entry = &event(&armed).bracket[0][0];
        let slot = entry.drivers.iter().position(|d| *d == armed.driver_of(12)).unwrap();
        assert_eq!(entry.lanes.unwrap()[slot], 1);
    }

    #[test]
    fn who_leaves_is_out_and_a_computer_rival_goes_on() {
        let mut random = seeded(4);
        let (_, _, w) = run(&weekend_of(4, 0), &all(4), |i| 9.0 + i as f64 / 10.0, &mut random);
        // 1 v 4 and 2 v 3. Player 4 leaves in the lobby: Player 1 goes on without a pass.
        let (armed, start) = arm_round(&w, &HashSet::from([11, 12, 13]), &HashMap::new(), &mut random);
        let mut racers = start.unwrap().racers;
        racers.sort();
        assert_eq!(racers, [12, 13]);
        assert_eq!(event(&armed).bracket[0].iter().find(|e| e.drivers.contains(&Some(0))).unwrap().how, Some(How::Forfeit));
        // Player 3 leaves in the race: only Player 2's pass comes in.
        let v = armed.heat.as_ref().unwrap().vehicle(1);
        let w = take_round(&armed, &HashMap::from([(v, RoundPass { et: Some(9.1), lane: Some(0), ..Default::default() })]), &HashSet::from([11, 12]), &mut random);
        let mut last = event(&w).bracket[1][0].drivers;
        last.sort();
        assert_eq!(last, [Some(0), Some(1)]);
        // Both finalists leave: it still ends.
        assert_eq!(event(&arm_round(&w, &HashSet::new(), &HashMap::new(), &mut random).0).phase, Phase::Done);

        let (_, _, solo) = run(&weekend_of(1, 2), &all(1), |_| 9.0, &mut random);
        let (last, _) = arm_round(&solo, &all(1), &HashMap::new(), &mut random);
        let over = take_round(&last, &HashMap::new(), &all(1), &mut random);
        assert_eq!(event(&over).phase, Phase::Done);
        assert_eq!(over.members[event(&over).winner.unwrap()], None, "the computer truck wins, though its machine left the race");
    }

    #[test]
    fn a_dead_heat_runs_that_pairing_again() {
        let (mut random, present) = (seeded(4), all(4));
        let (_, _, w) = run(&weekend_of(4, 0), &present, |i| 9.0 + i as f64 / 10.0, &mut random);
        let (_, _, next) = run(&w, &present, |i| if i == 1 || i == 2 { 9.0 } else { 8.0 + i as f64 }, &mut random);
        assert_eq!(event(&next).round, 0);
        let mut racers = next_racers(&next);
        racers.sort();
        assert_eq!(racers, [1, 2]);
        assert_eq!(open_pairings(&next).len(), 1);
        assert_eq!(next.to_value()["event"]["last"]["outcome"], "dead heat");
    }

    /// Made by OpenMTM2's own code (tests/fixtures/net-weekend.json: a round armed, and one taken).
    #[test]
    fn a_weekend_openmtm2_wrote_is_read_and_written_the_same() {
        let list: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/net-weekend.json")).unwrap();
        assert!(list.len() >= 3);
        for v in &list {
            let w = NetWeekend::from_value(v).expect("a whole weekend");
            // Whole numbers are written 9.0 here and 9 there.
            fn floats(v: &Value) -> Value {
                match v {
                    Value::Number(n) => Value::from(n.as_f64().unwrap()),
                    Value::Array(a) => a.iter().map(floats).collect(),
                    Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), floats(v))).collect()),
                    v => v.clone(),
                }
            }
            assert_eq!(floats(&w.to_value()), floats(v));
        }
        assert_eq!(NetWeekend::from_value(&serde_json::json!({})), None);
        assert_eq!(NetWeekend::from_value(&serde_json::json!({ "fill": 8 })), Some(NetWeekend::chosen(8)));
    }

    #[test]
    fn a_weekend_with_indexes_out_of_range_is_none() {
        let mut v = weekend_of(2, 4).to_value();
        v["heat"] = serde_json::json!({ "id": 1, "kind": "qualify", "seats": [40], "pairs": [] });
        assert_eq!(NetWeekend::from_value(&v), None);
    }
}
