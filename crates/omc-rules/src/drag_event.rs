//! A drag weekend, ported from OpenMTM2 `src/game/events/drag-event.js` (its cases from `tests/drag-event.test.mjs`):
//! Community Patch 3's drag event around the pass (MONSTER_EXE_ANALYSIS.md 6.4, "The drag weekend"). Qualifying seeds
//! a field of 2 to 16, a bracket with byes pairs them, and each pairing is driven, watched or simulated until one
//! driver is left.
//!
//! State and bracket maths only: it runs no races and picks neither its field nor its strip. A host (`drag_weekend`)
//! gives it both, runs each pass it asks for and hands back the pass's results. The state is plain data.
//!
//! The rules are CP3's as its author described them in writing; he provided no source code. The numbers that
//! description gives are used as given (the 4% scatter, one scrappy run in 25 of 10 to 22%, the 3% cap, the 5% foul
//! rate and its 4 to 7% range, the choker's 2.5 and 3.5). The personalities' own values, the reaction times and the
//! shape of the cap are OpenMTM2's.

use serde::{Deserialize, Serialize};

/// The field an event takes.
pub const MIN_FIELD: usize = 2;
pub const MAX_FIELD: usize = 16;
/// An elapsed time that can be a real pass, seconds.
const PLAUSIBLE_ET: [f64; 2] = [1.0, 30.0];
/// The pass's codes that count here (the drag race's `OUT`): 95 is the re-run flag, 96 and up a disqualification.
pub const RERUN: u32 = 95;
/// A truck that did not finish (the drag race's `OUT.TIMEOUT`).
pub const TIMEOUT: u32 = 96;

/// A computed time's scatter, the share of runs that are scrappy and what they cost, and how far under the baseline a
/// computed time can go.
const SCATTER: f64 = 0.04;
const SCRAPPY_RATE: f64 = 1.0 / 25.0;
const SCRAPPY_COST: [f64; 2] = [0.10, 0.22];
const BASELINE_CAP: f64 = 0.03;
/// The share of launches that are false starts at risk 1.
const FOUL_RATE: f64 = 0.05;
/// A false start's lead on the green, seconds (the tree runs half a second).
const FOUL_LEAD_S: [f64; 2] = [0.3, 0.5];
const CHOKER_SEMI: f64 = 2.5;
const CHOKER_FINAL: f64 = 3.5;

/// The computer drivers' personalities (`PERSONALITIES`), in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Personality {
    Steady,
    Quick,
    Hesitant,
    Wild,
    Choker,
}

/// A personality's numbers. `pace`: how quick, as a share of the baseline's speed. `spread`: how much of the scatter
/// the driver has. `risk`: the foul rate's multiplier, 0.8 (4%) to 1.4 (7%), which also sets how deep the driver
/// stages. `reaction`: the slowest launch, seconds after the green. `choker`: the risk is multiplied in the
/// semi-final and the final.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Traits {
    pub pace: f64,
    pub spread: f64,
    pub risk: f64,
    pub reaction: f64,
    pub choker: bool,
}

impl Personality {
    pub const ALL: [Personality; 5] = [Personality::Steady, Personality::Quick, Personality::Hesitant, Personality::Wild, Personality::Choker];

    pub fn traits(self) -> Traits {
        let t = |pace, spread, risk, reaction, choker| Traits { pace, spread, risk, reaction, choker };
        match self {
            Personality::Steady => t(1.0, 0.5, 0.8, 0.12, false),
            Personality::Quick => t(1.02, 1.0, 1.1, 0.1, false),
            Personality::Hesitant => t(0.99, 0.8, 0.8, 0.22, false),
            Personality::Wild => t(1.01, 1.2, 1.4, 0.08, false),
            Personality::Choker => t(1.01, 0.6, 0.9, 0.1, true),
        }
    }
}

/// Times are compared at hundredths, rounded.
pub fn hundredths(seconds: f64) -> f64 {
    // JavaScript's Math.round: halves go up.
    (seconds * 100.0 + 0.5).floor() / 100.0
}

fn plausible(et: Option<f64>) -> bool {
    et.is_some_and(|e| (PLAUSIBLE_ET[0]..=PLAUSIBLE_ET[1]).contains(&e))
}

fn between([low, high]: [f64; 2], random: &mut dyn FnMut() -> f64) -> f64 {
    low + (high - low) * random()
}

/// The bracket for a field: the field rounded up to 2, 4, 8 or 16.
pub fn bracket_size(field: usize) -> usize {
    let mut size = 2;
    while size < field {
        size *= 2;
    }
    size
}

/// The first round by seed, top to bottom, for a bracket of `size`: Community Patch 4 2.0.52.4's standard draw
/// (docs/CP4_ENGINE_UPDATES.md 9.1), `[[1, 8], [4, 5], [3, 6], [2, 7]]`. The two best can meet only in the final, the
/// four best only from the semi-finals.
pub fn first_round(size: usize) -> Vec<[usize; 2]> {
    let mut order = vec![1usize, 2];
    // Each seed meets its complement, every second pair turned over, so the halves alternate as a standard draw does.
    while order.len() < size {
        let n = order.len() * 2 + 1;
        order = order.iter().enumerate().flat_map(|(i, &seed)| if i % 2 == 1 { [n - seed, seed] } else { [seed, n - seed] }).collect();
    }
    (0..size / 2)
        .map(|p| {
            let (a, b) = (order[p * 2], order[p * 2 + 1]);
            [a.min(b), a.max(b)]
        })
        .collect()
}

/// A driver of the field as the host gives it; a computer driver without a personality is steady.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldEntry {
    pub name: String,
    pub truck: String,
    pub player: bool,
    pub personality: Option<Personality>,
}

/// A driver of the event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Driver {
    pub name: String,
    pub truck: String,
    pub player: bool,
    /// `None` for a player.
    pub personality: Option<Personality>,
    pub form: f64,
    pub qualify: Option<f64>,
    pub seed: Option<u32>,
    pub best: Option<f64>,
    pub lane_pace: [Option<f64>; 2],
    /// The round the driver went out in.
    pub out: Option<usize>,
    pub beaten_by: Option<usize>,
}

/// How a pairing was settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    Bye,
    Driven,
    Watched,
    Simulated,
    /// The other driver left the event (an online weekend's).
    Forfeit,
}

/// A pairing of the bracket. `drivers` are indexes into the event's drivers; `lanes` each slot's lane; `launch` each
/// computer driver's launch offset.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairEntry {
    pub drivers: [Option<usize>; 2],
    pub times: [Option<f64>; 2],
    pub dq: [bool; 2],
    pub rerun: bool,
    pub winner: Option<usize>,
    pub over: bool,
    pub how: Option<How>,
    pub lanes: Option<[usize; 2]>,
    pub launch: Option<[Option<f64>; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Qualifying,
    Bracket,
    Done,
}

/// What a pass came to: settled, or run again. Written as OpenMTM2 writes it (a room's weekend is read by both games);
/// the aliases are what this game's saved weekends had before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    #[serde(rename = "settled", alias = "Settled")]
    Settled,
    #[serde(rename = "dead heat", alias = "DeadHeat")]
    DeadHeat,
    #[serde(rename = "double dq", alias = "DoubleDq")]
    DoubleDq,
    #[serde(rename = "rerun", alias = "Rerun")]
    Rerun,
    #[serde(rename = "no result", alias = "NoResult")]
    NoResult,
}

/// What the last pass, simulation or bye came to, for the host to show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Last {
    pub round: usize,
    pub pair: usize,
    pub outcome: Outcome,
    pub how: How,
    pub drivers: [Option<usize>; 2],
    pub times: [Option<f64>; 2],
    pub dq: [bool; 2],
    pub winner: Option<usize>,
}

/// The strip the event runs on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Strip {
    pub file: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DragEvent {
    pub phase: Phase,
    pub strip: Strip,
    pub baseline: Option<f64>,
    pub size: usize,
    pub round: usize,
    pub winner: Option<usize>,
    pub drivers: Vec<Driver>,
    pub bracket: Vec<Vec<PairEntry>>,
    pub last: Option<Last>,
}

/// A new event, waiting for qualifying: 2 to 16 drivers.
pub fn create_drag_event(strip: Strip, field: &[FieldEntry]) -> Result<DragEvent, String> {
    if field.len() < MIN_FIELD || field.len() > MAX_FIELD {
        return Err(format!("A drag weekend takes {MIN_FIELD} to {MAX_FIELD} drivers, not {}.", field.len()));
    }
    let size = bracket_size(field.len());
    let rounds = size.trailing_zeros() as usize;
    Ok(DragEvent {
        phase: Phase::Qualifying,
        strip,
        baseline: None,
        size,
        round: 0,
        winner: None,
        drivers: field
            .iter()
            .map(|d| Driver {
                name: d.name.clone(),
                truck: d.truck.clone(),
                player: d.player,
                personality: if d.player { None } else { Some(d.personality.unwrap_or(Personality::Steady)) },
                form: 1.0,
                qualify: None,
                seed: None,
                best: None,
                lane_pace: [None, None],
                out: None,
                beaten_by: None,
            })
            .collect(),
        bracket: (0..rounds).map(|r| vec![PairEntry::default(); size >> (r + 1)]).collect(),
        last: None,
    })
}

/// A round's name: the Final, the Semi-final, then the Round of 8 and of 16.
pub fn round_name(event: &DragEvent, round: usize) -> String {
    match event.bracket.len() - round {
        1 => "Final".into(),
        2 => "Semi-final".into(),
        left => format!("Round of {}", 1usize << left),
    }
}

fn traits_of(driver: &Driver) -> Traits {
    driver.personality.unwrap_or(Personality::Steady).traits()
}

/// A driver's risk in a round: a choker's grows in the semi-final and the final.
fn risk_of(event: &DragEvent, driver: &Driver, round: usize) -> f64 {
    let p = traits_of(driver);
    let left = event.bracket.len() - round;
    p.risk * if p.choker { if left == 1 { CHOKER_FINAL } else if left == 2 { CHOKER_SEMI } else { 1.0 } } else { 1.0 }
}

/// The launch layer: a computer driver's reaction offset for one launch, seconds. Positive is a slow start, added to
/// the elapsed time since that runs from the green. Negative is a false start: driven, the truck leaves that long
/// before the green and the start beam gives the red light; simulated, it loses the pass. `round` is `None` in
/// qualifying.
pub fn launch_offset(event: &DragEvent, driver: &Driver, round: Option<usize>, random: &mut dyn FnMut() -> f64) -> f64 {
    let p = traits_of(driver);
    let risk = round.map_or(p.risk, |r| risk_of(event, driver, r));
    if random() < FOUL_RATE * risk {
        return -between(FOUL_LEAD_S, random);
    }
    p.reaction * random()
}

/// How deep a computer driver stages, as a share of the gap between the stage and start beams: the nervier, the
/// deeper, up to 85%. `None` for a player.
pub fn stage_depth(personality: Option<Personality>) -> Option<f64> {
    personality.map(|p| (0.2 + (p.traits().risk - 0.8) * 0.75).min(0.85))
}

/// The soft cap: a computed time beats the baseline by 3% at most, on a curve that flattens out, not a floor (a floor
/// would make dead heats).
fn capped(time: f64, baseline: f64) -> f64 {
    let gain = (baseline - time) / baseline;
    if gain <= 0.0 {
        time
    } else {
        baseline * (1.0 - BASELINE_CAP * (1.0 - (-gain / BASELINE_CAP).exp()))
    }
}

/// A computed pass for a computer driver, from `base` seconds: scattered by 4% (less for a steady driver), now and
/// then scrappy, the launch added, capped against the baseline. `None` for a false start.
fn computed_time(event: &DragEvent, driver: &Driver, base: f64, launch: Option<f64>, random: &mut dyn FnMut() -> f64) -> Option<f64> {
    let launch = launch.unwrap_or(0.0);
    if launch < 0.0 {
        return None;
    }
    let p = traits_of(driver);
    let mut time = base * (1.0 + SCATTER * p.spread * (random() * 2.0 - 1.0));
    if random() < SCRAPPY_RATE * p.risk {
        time *= 1.0 + between(SCRAPPY_COST, random);
    }
    Some(hundredths(capped(time + launch, event.baseline.unwrap_or(10.0))))
}

/// What a player made of their qualifying pass alone.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct QualifyPass {
    pub et: Option<f64>,
    pub out: bool,
    pub lane: Option<usize>,
}

/// Close qualifying. `passes[i]` is what player i made of their pass alone. `baseline` is the measurement truck's
/// elapsed time: a plain computer truck that ran beside the player, the yardstick every computed time comes from
/// (without one, the fastest player's time stands in). Each computer driver's time is computed from it by their pace;
/// a computed false start is no time. Fastest first is the seeding; no time seeds last.
pub fn close_qualifying(event: &mut DragEvent, passes: &[Option<QualifyPass>], baseline: Option<f64>, random: &mut dyn FnMut() -> f64) -> Result<(), String> {
    if event.phase != Phase::Qualifying {
        return Err("Qualifying is over.".into());
    }
    for (i, d) in event.drivers.iter_mut().enumerate() {
        if !d.player {
            continue;
        }
        let pass = passes.get(i).copied().flatten();
        d.qualify = pass.filter(|p| !p.out && plausible(p.et)).and_then(|p| p.et).map(hundredths);
        note_time(d, d.qualify, pass.and_then(|p| p.lane));
    }
    let played: Vec<f64> = event.drivers.iter().filter(|d| d.player).filter_map(|d| d.qualify).collect();
    event.baseline = Some(if plausible(baseline) { baseline.unwrap_or(10.0) } else if played.is_empty() { 10.0 } else { played.iter().copied().fold(f64::INFINITY, f64::min) });
    let base = event.baseline.unwrap_or(10.0);
    for i in 0..event.drivers.len() {
        if event.drivers[i].player {
            continue;
        }
        let d = &event.drivers[i];
        let launch = launch_offset(event, d, None, random);
        let q = computed_time(event, d, base / traits_of(d).pace, Some(launch), random);
        let d = &mut event.drivers[i];
        d.qualify = q;
        if q.is_some() {
            d.best = q;
        }
    }
    let mut order: Vec<usize> = (0..event.drivers.len()).collect();
    let key = |i: usize| event.drivers[i].qualify.unwrap_or(f64::INFINITY);
    order.sort_by(|&a, &b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
    for (k, &i) in order.iter().enumerate() {
        event.drivers[i].seed = Some(k as u32 + 1);
    }
    // A seed the field does not reach is a bye: the driver it would have met goes through at once.
    for (p, [a, b]) in first_round(event.size).into_iter().enumerate() {
        event.bracket[0][p].drivers = [order.get(a - 1).copied(), order.get(b - 1).copied()];
    }
    event.phase = Phase::Bracket;
    event.round = 0;
    for p in 0..event.bracket[0].len() {
        let entry = &mut event.bracket[0][p];
        if entry.drivers[0].is_some() && entry.drivers[1].is_some() {
            continue;
        }
        entry.winner = Some(if entry.drivers[0].is_some() { 0 } else { 1 });
        entry.over = true;
        entry.how = Some(How::Bye);
        advance(event, 0, p);
    }
    next_round(event, random);
    Ok(())
}

/// Keep a driver's time: their best pass, and their best in that lane.
fn note_time(driver: &mut Driver, time: Option<f64>, lane: Option<usize>) {
    let Some(time) = time else { return };
    if driver.best.is_none_or(|b| time < b) {
        driver.best = Some(time);
    }
    if let Some(lane @ (0 | 1)) = lane {
        if driver.lane_pace[lane].is_none_or(|p| time < p) {
            driver.lane_pace[lane] = Some(time);
        }
    }
}

/// Put a settled pair's winner into the next round: pair p's goes to pair p / 2, as its first driver when p is even.
fn advance(event: &mut DragEvent, round: usize, pair: usize) {
    let entry = &event.bracket[round][pair];
    let w = entry.winner.expect("a winner");
    let (winner, loser) = (entry.drivers[w], entry.drivers[1 - w]);
    if let Some(l) = loser {
        event.drivers[l].out = Some(round);
        event.drivers[l].beaten_by = winner;
    }
    if round + 1 < event.bracket.len() {
        event.bracket[round + 1][pair >> 1].drivers[pair & 1] = winner;
    } else {
        event.winner = winner;
        event.phase = Phase::Done;
    }
}

/// Move on when the round is settled: everyone still in gets a new form, and the pairings their launches and lanes.
fn next_round(event: &mut DragEvent, random: &mut dyn FnMut() -> f64) {
    if event.phase != Phase::Bracket {
        return;
    }
    if event.bracket[event.round].iter().all(|e| e.over) {
        event.round += 1;
        let round = event.round;
        for p in 0..event.bracket[round].len() {
            for i in event.bracket[round][p].drivers.into_iter().flatten() {
                if !event.drivers[i].player {
                    event.drivers[i].form = 1.0 + (random() * 2.0 - 1.0) * 0.01;
                }
            }
        }
    }
    let round = event.round;
    for p in 0..event.bracket[round].len() {
        if !event.bracket[round][p].over {
            arm(event, round, p, random);
        }
    }
}

/// The better seed of a pairing, as a slot.
pub fn chooser_of(event: &DragEvent, entry: &PairEntry) -> usize {
    let seed = |slot: usize| entry.drivers[slot].and_then(|i| event.drivers[i].seed).unwrap_or(u32::MAX);
    if seed(0) <= seed(1) {
        0
    } else {
        1
    }
}

/// Roll what a pairing is run with, once, so that watching it and simulating it are the same pass: each computer
/// driver's launch, and the lanes when a computer driver has the choice (the lane it has been quicker in this
/// weekend, else a coin).
fn arm(event: &mut DragEvent, round: usize, pair: usize, random: &mut dyn FnMut() -> f64) {
    let entry = event.bracket[round][pair].clone();
    let drivers = entry.drivers.map(|i| i.map(|i| event.drivers[i].clone()));
    if entry.launch.is_none() {
        let launch = drivers.clone().map(|d| d.filter(|d| !d.player).map(|d| launch_offset(event, &d, Some(round), random)));
        event.bracket[round][pair].launch = Some(launch);
    }
    if entry.lanes.is_some() {
        return;
    }
    let slot = chooser_of(event, &entry);
    let Some(chooser) = &drivers[slot] else { return };
    if chooser.player {
        return;
    }
    let lane = match chooser.lane_pace {
        [Some(l), Some(r)] if l != r => {
            if l < r {
                0
            } else {
                1
            }
        }
        _ => {
            if random() < 0.5 {
                0
            } else {
                1
            }
        }
    };
    event.bracket[round][pair].lanes = Some(if slot == 0 { [lane, 1 - lane] } else { [1 - lane, lane] });
}

/// The pairing to run next: the round's first one not settled. `drivers` are its two (indexes), `has_player` whether
/// a player is in it, `chooser` the slot of the better seed, who picks the lane, `lanes` each slot's lane (`None`
/// until a player who has the choice makes it, `choose_lane`), `launch` each computer driver's launch offset.
#[derive(Debug, Clone, PartialEq)]
pub struct Pairing {
    pub round: usize,
    pub pair: usize,
    pub drivers: [usize; 2],
    pub has_player: bool,
    pub chooser: usize,
    pub lanes: Option<[usize; 2]>,
    pub launch: [Option<f64>; 2],
}

pub fn current_pairing(event: &DragEvent) -> Option<Pairing> {
    if event.phase != Phase::Bracket {
        return None;
    }
    let pair = event.bracket[event.round].iter().position(|e| !e.over)?;
    let entry = &event.bracket[event.round][pair];
    let drivers = [entry.drivers[0]?, entry.drivers[1]?];
    Some(Pairing {
        round: event.round,
        pair,
        drivers,
        has_player: drivers.iter().any(|&i| event.drivers[i].player),
        chooser: chooser_of(event, entry),
        lanes: entry.lanes,
        launch: entry.launch.unwrap_or([None, None]),
    })
}

/// The better seed's lane, when a player has the choice: the other driver takes what is left.
pub fn choose_lane(event: &mut DragEvent, lane: usize) {
    let Some(p) = current_pairing(event) else { return };
    choose_lane_of(event, lane, p.pair);
}

/// [`choose_lane`] for one of the round's pairings, when several are run at once (`net_weekend`).
pub fn choose_lane_of(event: &mut DragEvent, lane: usize, pair: usize) {
    let lane = lane.min(1);
    let entry = &event.bracket[event.round][pair];
    let lanes = if chooser_of(event, entry) == 0 { [lane, 1 - lane] } else { [1 - lane, lane] };
    event.bracket[event.round][pair].lanes = Some(lanes);
}

/// What a driver made of a pass: its elapsed time and its code from 95 up, or `None` for a clean run.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PassTime {
    pub et: Option<f64>,
    pub code: Option<u32>,
}

struct Read {
    et: Option<f64>,
    dq: bool,
    rerun: bool,
}

/// A pass was run. `results[slot]` is what each driver made of it, or `None` for a truck that was not on the strip.
/// `how` is Driven or Watched. Returns the outcome: Settled, or a dead heat, a double disqualification, a re-run or no
/// result, after which the whole pairing is run again (its times stay on show).
pub fn record_pass(event: &mut DragEvent, results: [Option<PassTime>; 2], random: &mut dyn FnMut() -> f64, how: How) -> Option<Outcome> {
    let p = current_pairing(event)?;
    record_pass_of(event, p.pair, results, random, how)
}

/// [`record_pass`] for one of the round's pairings, when several are run at once (`net_weekend`).
pub fn record_pass_of(event: &mut DragEvent, pair: usize, results: [Option<PassTime>; 2], random: &mut dyn FnMut() -> f64, how: How) -> Option<Outcome> {
    let round = event.round;
    let entry = event.bracket.get(round)?.get(pair)?;
    let drivers = [entry.drivers[0]?, entry.drivers[1]?];
    let lanes = entry.lanes;
    let read = results.map(|r| Read {
        et: r.filter(|r| r.code.unwrap_or(0) == 0 && plausible(r.et)).and_then(|r| r.et).map(hundredths),
        dq: r.is_none_or(|r| r.code.unwrap_or(0) > RERUN),
        rerun: r.is_some_and(|r| r.code == Some(RERUN)),
    });
    for (slot, r) in read.iter().enumerate() {
        note_time(&mut event.drivers[drivers[slot]], r.et, lanes.map(|l| l[slot]));
    }
    Some(settle(event, round, pair, read, how, random))
}

/// A pairing whose player left the event: the driver in slot `winner` goes on without a pass.
pub fn forfeit_pairing(event: &mut DragEvent, pair: usize, winner: usize, random: &mut dyn FnMut() -> f64) -> Outcome {
    let round = event.round;
    let read = [0, 1].map(|slot| Read { et: None, dq: slot != winner, rerun: false });
    settle(event, round, pair, read, How::Forfeit, random)
}

/// Settle a pairing of two computer drivers without running it: each driver's own qualifying time is the base, then
/// their form, the scatter, the launch the pairing was armed with (a false start loses) and the cap. `pair` defaults
/// to the current pairing's.
pub fn simulate_pairing(event: &mut DragEvent, random: &mut dyn FnMut() -> f64, pair: Option<usize>) -> Result<Outcome, String> {
    let round = event.round;
    let pair = pair.or_else(|| current_pairing(event).map(|p| p.pair));
    let entry = pair.and_then(|p| event.bracket.get(round)?.get(p)).cloned();
    let refuse = || "Only a pairing of two computer drivers can be simulated.".to_string();
    let (Some(pair), Some(entry)) = (pair, entry) else { return Err(refuse()) };
    if entry.over || entry.drivers.iter().any(|i| i.is_none_or(|i| event.drivers[i].player)) {
        return Err(refuse());
    }
    let baseline = event.baseline.unwrap_or(10.0);
    let launch = entry.launch.unwrap_or([None, None]);
    let mut read: Vec<Read> = Vec::with_capacity(2);
    for slot in 0..2 {
        let d = &event.drivers[entry.drivers[slot].expect("a driver")];
        let et = computed_time(event, d, d.qualify.unwrap_or(baseline * 1.08) / d.form, launch[slot], random);
        read.push(Read { et, dq: et.is_none(), rerun: false });
    }
    let read: [Read; 2] = read.try_into().unwrap_or_else(|_| unreachable!());
    Ok(settle(event, round, pair, read, How::Simulated, random))
}

/// Run All Others: simulate every pairing of two computer drivers left in the round. A pairing that must go again is
/// simulated again.
pub fn simulate_others(event: &mut DragEvent, random: &mut dyn FnMut() -> f64) {
    if event.phase != Phase::Bracket {
        return;
    }
    let round = event.round;
    for pair in 0..event.bracket[round].len() {
        let entry = &event.bracket[round][pair];
        if entry.over || entry.drivers.iter().any(|i| i.is_some_and(|i| event.drivers[i].player)) {
            continue;
        }
        let mut tries = 0;
        while tries < 50 && !event.bracket[round][pair].over && event.round == round {
            if simulate_pairing(event, random, Some(pair)).is_err() {
                break;
            }
            tries += 1;
        }
    }
}

/// Whether the round has a pairing of two computer drivers to simulate next.
pub fn can_simulate(event: &DragEvent) -> bool {
    current_pairing(event).is_some_and(|p| !p.has_player)
}

fn settle(event: &mut DragEvent, round: usize, pair: usize, read: [Read; 2], how: How, random: &mut dyn FnMut() -> f64) -> Outcome {
    let entry = &mut event.bracket[round][pair];
    entry.times = [read[0].et, read[1].et];
    entry.dq = [read[0].dq, read[1].dq];
    entry.rerun = read.iter().any(|r| r.rerun);
    entry.how = Some(how);
    let mut winner = None;
    let mut outcome = Outcome::Settled;
    // A truck hit by a disqualified one counts as a double disqualification: the whole pairing goes again.
    if entry.rerun {
        outcome = Outcome::Rerun;
    } else if read[0].dq && read[1].dq {
        outcome = Outcome::DoubleDq;
    } else if read[0].dq != read[1].dq {
        // One disqualified: the other wins, finished or not.
        winner = Some(if read[0].dq { 1 } else { 0 });
    } else {
        match (read[0].et, read[1].et) {
            (None, None) => outcome = Outcome::NoResult,
            // One never finished: the other wins with a real time.
            (None, Some(_)) => winner = Some(1),
            (Some(_), None) => winner = Some(0),
            (Some(a), Some(b)) if a == b => outcome = Outcome::DeadHeat,
            (Some(a), Some(b)) => winner = Some(if a < b { 0 } else { 1 }),
        }
    }
    event.last = Some(Last { round, pair, outcome, how, drivers: entry.drivers, times: entry.times, dq: entry.dq, winner });
    let Some(w) = winner else {
        // Run again with new launches; the lanes a computer driver chose are chosen again, a player is asked again.
        entry.launch = None;
        entry.lanes = None;
        arm(event, round, pair, random);
        return outcome;
    };
    entry.winner = Some(w);
    entry.over = true;
    advance(event, round, pair);
    next_round(event, random);
    outcome
}

/// The chance that the current pairing's first driver wins, from the numbers a simulation uses (display only), or
/// `None` when a player is in it: a player has no computed time.
pub fn win_odds(event: &DragEvent, random: &mut dyn FnMut() -> f64, samples: usize) -> Option<f64> {
    let p = current_pairing(event)?;
    if p.has_player {
        return None;
    }
    let baseline = event.baseline.unwrap_or(10.0);
    let drivers = p.drivers.map(|i| &event.drivers[i]);
    let (mut wins, mut counted) = (0usize, 0usize);
    for _ in 0..samples {
        let mut time = |d: &Driver| {
            let launch = launch_offset(event, d, Some(p.round), random);
            computed_time(event, d, d.qualify.unwrap_or(baseline * 1.08) / d.form, Some(launch), random)
        };
        let a = time(drivers[0]);
        let b = time(drivers[1]);
        if (a.is_none() && b.is_none()) || a == b {
            continue;
        }
        counted += 1;
        if b.is_none() || a.zip(b).is_some_and(|(a, b)| a < b) {
            wins += 1;
        }
    }
    Some(if counted > 0 { wins as f64 / counted as f64 } else { 0.5 })
}

/// The final order (driver indexes): the winner, then by the round each driver went out in, the later the better, and
/// within a round by best elapsed time.
pub fn final_order(event: &DragEvent) -> Vec<usize> {
    let rank = |i: usize| -> f64 {
        if Some(i) == event.winner {
            f64::INFINITY
        } else {
            match event.drivers[i].out {
                Some(o) => o as f64,
                None if event.phase == Phase::Done => -1.0,
                None => event.round as f64,
            }
        }
    };
    let best = |i: usize| event.drivers[i].best.unwrap_or(f64::INFINITY);
    let seed = |i: usize| event.drivers[i].seed.unwrap_or(99);
    let mut order: Vec<usize> = (0..event.drivers.len()).collect();
    order.sort_by(|&a, &b| {
        rank(b)
            .partial_cmp(&rank(a))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(best(a).partial_cmp(&best(b)).unwrap_or(std::cmp::Ordering::Equal))
            .then(seed(a).cmp(&seed(b)))
            .then(a.cmp(&b))
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: usize, personality: Personality) -> Vec<FieldEntry> {
        (0..n).map(|i| FieldEntry { name: if i > 0 { format!("Cpu{i}") } else { "You".into() }, truck: format!("T{i}.TRK"), player: i == 0, personality: Some(personality) }).collect()
    }

    /// A random source that hands out these values in turn.
    fn seq(values: &[f64]) -> impl FnMut() -> f64 {
        let values = values.to_vec();
        let mut k = 0;
        move || {
            let v = values[k % values.len()];
            k += 1;
            v
        }
    }

    /// A seeded source, for runs that only need to be repeatable (the JS LCG in doubles).
    pub(crate) fn seeded(seed: u32) -> impl FnMut() -> f64 {
        let mut s = seed as f64;
        move || {
            s = (s * 1103515245.0 + 12345.0) % 2147483648.0;
            s / 2147483648.0
        }
    }

    fn mid() -> impl FnMut() -> f64 {
        || 0.5
    }

    fn strip() -> Strip {
        Strip { file: "DRAG3.SIT".into(), name: "B.C. Place".into() }
    }

    /// An event of `n` drivers, qualified: the baseline 4 s, the player in `et`. With MID every steady driver computes
    /// 4.06 s.
    fn qualified(n: usize, et: f64, random: &mut dyn FnMut() -> f64, personality: Personality) -> DragEvent {
        let mut event = create_drag_event(strip(), &field(n, personality)).unwrap();
        close_qualifying(&mut event, &[Some(QualifyPass { et: Some(et), out: false, lane: Some(0) })], Some(4.0), random).unwrap();
        event
    }

    fn q(n: usize) -> DragEvent {
        qualified(n, 3.5, &mut mid(), Personality::Steady)
    }

    fn clean(et: f64) -> Option<PassTime> {
        Some(PassTime { et: Some(et), code: None })
    }

    fn coded(code: u32) -> Option<PassTime> {
        Some(PassTime { et: None, code: Some(code) })
    }

    fn seeds(event: &DragEvent, round: usize) -> Vec<[Option<u32>; 2]> {
        event.bracket[round].iter().map(|p| p.drivers.map(|i| i.and_then(|i| event.drivers[i].seed))).collect()
    }

    #[test]
    fn a_field_is_2_to_16_in_a_bracket_of_2_4_8_or_16() {
        assert!(create_drag_event(Strip::default(), &field(1, Personality::Steady)).is_err());
        assert!(create_drag_event(Strip::default(), &field(17, Personality::Steady)).is_err());
        assert_eq!([2, 3, 4, 5, 8, 9, 16].map(bracket_size), [2, 4, 4, 8, 8, 16, 16]);
        let event = create_drag_event(Strip::default(), &field(16, Personality::Steady)).unwrap();
        assert_eq!((0..4).map(|r| round_name(&event, r)).collect::<Vec<_>>(), ["Round of 16", "Round of 8", "Semi-final", "Final"]);
        assert_eq!(round_name(&create_drag_event(Strip::default(), &field(2, Personality::Steady)).unwrap(), 0), "Final");
    }

    #[test]
    fn the_first_round_the_two_best_seeds_can_meet_only_in_the_final() {
        assert_eq!(first_round(2), [[1, 2]]);
        assert_eq!(first_round(4), [[1, 4], [2, 3]]);
        assert_eq!(first_round(8), [[1, 8], [4, 5], [3, 6], [2, 7]], "CP4 2.0.52.4's standard draw");
        assert_eq!(first_round(16), [[1, 16], [8, 9], [5, 12], [4, 13], [3, 14], [6, 11], [7, 10], [2, 15]]);
        let sixteen = first_round(16);
        let half = |seed: usize| sixteen.iter().position(|p| p.contains(&seed)).unwrap() / 4;
        assert_ne!(half(1), half(2));
        assert!(sixteen.iter().all(|[a, b]| a + b == 17));
    }

    #[test]
    fn qualifying_the_players_own_time_a_computer_drivers_from_the_baseline() {
        let event = q(4);
        assert_eq!(event.baseline, Some(4.0));
        assert_eq!(event.drivers[0].qualify, Some(3.5));
        // Steady: pace 1, no scatter at the middle, a launch of half its 0.12 s reaction.
        assert_eq!(event.drivers[1].qualify, Some(4.06));
        assert_eq!(event.drivers[0].seed, Some(1));
        assert_eq!(event.drivers[0].lane_pace[0], Some(3.5));
        assert_eq!(event.phase, Phase::Bracket);
    }

    #[test]
    fn qualifying_a_computed_time_beats_the_baseline_by_3_percent_at_most() {
        let mut event = create_drag_event(Strip::default(), &field(2, Personality::Quick)).unwrap();
        // The fastest a quick driver computes: no foul, the scatter all the way down, no launch delay.
        close_qualifying(&mut event, &[Some(QualifyPass { et: Some(5.0), ..Default::default() })], Some(4.0), &mut seq(&[0.99, 0.0, 0.0, 0.99])).unwrap();
        let fast = event.drivers[1].qualify.unwrap();
        assert!((4.0 * 0.97..4.0).contains(&fast), "{fast}");
    }

    #[test]
    fn qualifying_no_time_seeds_last() {
        let mut event = create_drag_event(Strip::default(), &field(3, Personality::Steady)).unwrap();
        // The first computer driver's launch roll is a foul (under 5% x 0.8); the second's is not.
        close_qualifying(&mut event, &[Some(QualifyPass { et: None, out: true, lane: None })], Some(4.0), &mut seq(&[0.01, 0.5, 0.5, 0.5, 0.5, 0.5])).unwrap();
        assert_eq!(event.drivers[0].qualify, None);
        assert_eq!(event.drivers[1].qualify, None);
        assert_eq!(event.drivers[2].seed, Some(1));
        let mut s = [event.drivers[0].seed.unwrap(), event.drivers[1].seed.unwrap()];
        s.sort();
        assert_eq!(s, [2, 3]);
    }

    #[test]
    fn byes_send_their_pairs_driver_straight_through() {
        let event = q(5);
        assert_eq!(seeds(&event, 0), [[Some(1), None], [Some(4), Some(5)], [Some(3), None], [Some(2), None]], "the standard draw's order");
        assert_eq!(event.bracket[0][0].how, Some(How::Bye));
        assert_eq!(event.bracket[1][0].drivers[0], Some(0), "seed 1 is in the semi-final already");
        assert_eq!(current_pairing(&event).unwrap().pair, 1);
        assert_eq!(event.round, 0);
    }

    #[test]
    fn the_lanes_the_better_seed_chooses() {
        let mut event = q(2);
        let mine = current_pairing(&event).unwrap();
        assert_eq!(mine.chooser, 0);
        assert_eq!(mine.lanes, None, "a player with the choice is asked");
        choose_lane(&mut event, 1);
        assert_eq!(current_pairing(&event).unwrap().lanes, Some([1, 0]));
        // The player seeds last: the computer driver chooses, by a coin while it has run in neither lane.
        let other = qualified(2, 9.0, &mut seq(&[0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.9]), Personality::Steady);
        let p = current_pairing(&other).unwrap();
        assert!(!other.drivers[p.drivers[p.chooser]].player);
        let lanes = p.lanes.unwrap();
        assert_eq!(lanes[0] + lanes[1], 1);
    }

    #[test]
    fn a_pass_the_lower_time_wins_and_moves_up() {
        let mut event = q(4);
        choose_lane(&mut event, 0);
        let drivers = current_pairing(&event).unwrap().drivers;
        assert_eq!(record_pass(&mut event, [clean(3.514), clean(3.6)], &mut mid(), How::Driven), Some(Outcome::Settled));
        assert_eq!(event.bracket[0][0].times, [Some(3.51), Some(3.6)]);
        assert_eq!(event.bracket[1][0].drivers[0], Some(drivers[0]));
        assert_eq!(event.drivers[drivers[1]].out, Some(0));
        assert_eq!(event.drivers[drivers[1]].beaten_by, Some(drivers[0]));
        assert_eq!(event.drivers[drivers[0]].lane_pace[0], Some(3.5), "the quicker qualifying pass in that lane stands");
    }

    #[test]
    fn one_truck_disqualified_the_other_wins() {
        let mut event = q(2);
        choose_lane(&mut event, 0);
        assert_eq!(record_pass(&mut event, [coded(96), coded(99)], &mut mid(), How::Driven), Some(Outcome::DoubleDq));
        choose_lane(&mut event, 0);
        assert_eq!(record_pass(&mut event, [Some(PassTime::default()), coded(99)], &mut mid(), How::Driven), Some(Outcome::Settled));
        assert_eq!(event.winner, Some(0));
        assert_eq!(event.phase, Phase::Done);
    }

    #[test]
    fn a_dead_heat_two_dqs_or_a_spoilt_pass_run_again() {
        let mut event = q(2);
        choose_lane(&mut event, 0);
        assert_eq!(record_pass(&mut event, [clean(3.501), clean(3.499)], &mut mid(), How::Driven), Some(Outcome::DeadHeat));
        assert_eq!(event.last.as_ref().unwrap().times, [Some(3.5), Some(3.5)]);
        assert_eq!(current_pairing(&event).unwrap().lanes, None, "the lane is chosen again");
        choose_lane(&mut event, 1);
        // A disqualified truck hit the clean one: both run again, the disqualified one too.
        assert_eq!(record_pass(&mut event, [coded(95), coded(99)], &mut mid(), How::Driven), Some(Outcome::Rerun));
        assert!(!event.bracket[0][0].over);
        choose_lane(&mut event, 1);
        assert_eq!(record_pass(&mut event, [None, clean(4.0)], &mut mid(), How::Driven), Some(Outcome::Settled));
        assert_eq!(event.winner, Some(1), "a truck missing from the strip is out");
    }

    #[test]
    fn the_launch_layer_false_starts_and_chokers() {
        let event = create_drag_event(Strip::default(), &field(8, Personality::Choker)).unwrap();
        let rate = |round: usize| {
            let mut random = seeded(7);
            let fouls = (0..20000).filter(|_| launch_offset(&event, &event.drivers[1], Some(round), &mut random) < 0.0).count();
            fouls as f64 / 20000.0
        };
        let base = 0.05 * Personality::Choker.traits().risk;
        assert!((rate(0) - base).abs() < 0.01);
        assert!((rate(1) - base * 2.5).abs() < 0.015);
        assert!((rate(2) - base * 3.5).abs() < 0.015);
        assert!(rate(2) > 0.12 && rate(2) < 0.2, "about one final in six");
        for p in Personality::ALL {
            let r = 0.05 * p.traits().risk;
            assert!((0.04 - 1e-9..=0.07 + 1e-9).contains(&r));
        }
        assert!(stage_depth(Some(Personality::Wild)) > stage_depth(Some(Personality::Steady)));
        assert!(stage_depth(Some(Personality::Wild)).unwrap() <= 0.85);
        assert_eq!(stage_depth(None), None);
    }

    #[test]
    fn simulate_only_two_computer_drivers() {
        let mut event = qualified(4, 9.0, &mut mid(), Personality::Steady);
        // The player seeds last and meets seed 1 in pair 0.
        assert!(!can_simulate(&event));
        assert!(simulate_pairing(&mut event, &mut mid(), None).is_err());
        assert_eq!(win_odds(&event, &mut mid(), 400), None);
        record_pass(&mut event, [clean(4.0), clean(3.0)], &mut mid(), How::Driven);
        assert!(can_simulate(&event));
        let odds = win_odds(&event, &mut seeded(3), 400).unwrap();
        assert!(odds > 0.2 && odds < 0.8, "{odds}");
        let p = current_pairing(&event).unwrap();
        event.bracket[p.round][p.pair].launch = Some([Some(-0.4), Some(0.05)]);
        assert_eq!(simulate_pairing(&mut event, &mut mid(), None), Ok(Outcome::Settled));
        let last = event.last.as_ref().unwrap();
        assert_eq!(last.how, How::Simulated);
        assert!(last.dq[0]);
        assert_eq!(last.winner, Some(1));
    }

    #[test]
    fn run_all_others_every_pairing_of_computer_drivers_and_none_with_a_player() {
        let mut event = qualified(8, 3.5, &mut seeded(11), Personality::Steady);
        simulate_others(&mut event, &mut seeded(5));
        assert_eq!(event.round, 0);
        assert_eq!(event.bracket[0].iter().map(|e| e.over).collect::<Vec<_>>(), [false, true, true, true]);
        assert!(current_pairing(&event).unwrap().has_player);
    }

    #[test]
    fn the_final_order_the_winner_then_by_round_then_by_best_time() {
        let mut event = qualified(4, 3.5, &mut seeded(2), Personality::Steady);
        choose_lane(&mut event, 0);
        record_pass(&mut event, [clean(3.5), clean(3.9)], &mut seeded(4), How::Driven);
        simulate_others(&mut event, &mut seeded(6));
        assert_eq!(event.round, 1);
        let finalists = current_pairing(&event).unwrap().drivers;
        if current_pairing(&event).unwrap().lanes.is_none() {
            choose_lane(&mut event, 0);
        }
        record_pass(&mut event, finalists.map(|i| clean(if i == 0 { 3.4 } else { 3.8 })), &mut seeded(8), How::Driven);
        assert_eq!(event.phase, Phase::Done);
        assert_eq!(event.winner, Some(0));
        let order = final_order(&event);
        assert_eq!(order[0], 0);
        assert_eq!(order[1], *finalists.iter().find(|&&i| i != 0).unwrap());
        let (third, fourth) = (&event.drivers[order[2]], &event.drivers[order[3]]);
        assert!(third.out == Some(0) && fourth.out == Some(0) && third.best.unwrap_or(f64::INFINITY) <= fourth.best.unwrap_or(f64::INFINITY));
    }

    #[test]
    fn the_state_is_plain_data_it_survives_a_round_trip_through_json() {
        let event = qualified(8, 9.0, &mut seeded(3), Personality::Steady);
        let mut copy: DragEvent = serde_json::from_str(&serde_json::to_string(&event).unwrap()).unwrap();
        assert_eq!(copy, event);
        simulate_others(&mut copy, &mut seeded(9));
        assert!(copy.bracket[0].iter().filter(|e| e.over).count() >= 3);
    }
}
