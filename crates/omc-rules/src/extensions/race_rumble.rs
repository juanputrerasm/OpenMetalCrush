//! Race & Rumble's rules, ported from OpenMTM2 `src/game/extensions/race-rumble.js` (docs/EXTENSIONS.md, "Shipped
//! extension: Race & Rumble"), an addition, not in the game. The race is the track's own circuit race. Three ways to
//! play it (`variant`):
//!
//! - "classic", after the MTM community's rules (mtm2.com/~mtmg/rnr.php): teams of a Racer and a Blocker; the first
//!   racer home wins it for its team;
//! - "timed", the Racers against the Blockers and the clock;
//! - "chase", Monster Truck Madness 64's: one Suspect races, every other truck is a Cop that scores busts by nearness.
//!
//! Blockers are not in the race: no checkpoints, no laps, no place while it runs (`racer_places`). The runtime is
//! `omc-sim`'s `extensions::race_rumble`; the race screen's side is `super::race_loader`.

use super::net_wire::{by_vehicle, from_vehicles, local_index, vehicle_index};
use super::teams::{TEAM_COLOURS, TEAM_NAMES};
use super::{TeamPick, TeamPicker};
use serde_json::{json, Map, Value};

pub const DEFAULT_RNR_LAPS: u32 = 3;
pub const DEFAULT_RNR_MINUTES: f64 = 5.0;
/// A truck's role; in the timed block it is also its side: 0 the Racers, 1 the Blockers.
pub const RACER: u32 = 0;
pub const BLOCKER: u32 = 1;
pub const ROLE_NAMES: [&str; 2] = ["Racer", "Blocker"];
/// The timed block's two sides' names, by role.
pub const SIDE_NAMES: [&str; 2] = ["Racers", "Blockers"];
pub const RNR_CLASSIC: &str = "classic";
pub const RNR_TIMED: &str = "timed";
pub const RNR_CHASE: &str = "chase";
/// cops-robbers.js `ROBBER_COLOUR`, `COP_COLOUR`, `COP_NAME`.
pub const ROBBER_COLOUR: &str = "#ff4436";
pub const COP_COLOUR: &str = "#3f8cff";
pub const COP_NAME: &str = "Cop";
/// The chase's roles' names (a suspect races, a cop blocks) and colours.
pub const SUSPECT_NAME: &str = "Suspect";
pub const CHASE_ROLE_NAMES: [&str; 2] = [SUSPECT_NAME, COP_NAME];
pub const CHASE_COLOURS: [&str; 2] = [ROBBER_COLOUR, COP_COLOUR];
/// A cop this near the suspect busts it, for this many busts; none for this long after one (feet, count, seconds).
pub const CHASE_BUST_FT: f64 = 30.0;
pub const CHASE_BUST_POINTS: f64 = 1.0;
pub const CHASE_COOLDOWN_S: f64 = 3.0;
/// A classic team is two trucks; as many teams as the field fills, four at most.
pub const RNR_TEAM_SIZE: usize = 2;
pub const RNR_MAX_TEAMS: u32 = TEAM_NAMES.len() as u32;
/// A truck of another team this near a racer going this slowly, or this near whatever its speed, is blocking it.
pub const BLOCKING_FT: f64 = 45.0;
pub const HELD_FT_S: f64 = 25.0;
pub const PINNED_FT: f64 = 22.0;
/// The lead racer is too far past this distance; a racer nearer than this share of the lead's is then the target.
pub const LEAD_FAR_FT: f64 = 700.0;
pub const CLOSER_SHARE: f64 = 0.5;
/// A hit on a racer counts as a block when it was doing at least this speed and is held under this one in the window.
pub const BLOCK_FROM_FT_S: f64 = 30.0;
pub const BLOCK_TO_FT_S: f64 = 8.0;
pub const BLOCK_WINDOW_S: f64 = 2.5;
/// A racer whose up axis is under this has been rolled over; a blocker cheers at most once in this many seconds.
pub const ROLLED_UP: f64 = 0.3;
pub const CHEER_GAP_S: f64 = 6.0;

/// The manifest's `teamPicker`: classic, each truck's team and role; the timed block and the chase, the role alone.
pub fn rnr_team_picker(settings: &Map<String, Value>) -> TeamPicker {
    match rnr_variant(settings.get("variant").and_then(Value::as_str)) {
        RNR_CHASE => TeamPicker { teams: 0, team_names: &[], team_colours: &[], roles: Some(&CHASE_ROLE_NAMES), role_colours: Some(&CHASE_COLOURS) },
        RNR_TIMED => TeamPicker { teams: 0, team_names: &[], team_colours: &[], roles: Some(&SIDE_NAMES), role_colours: Some(TWO_COLOURS) },
        _ => TeamPicker { teams: RNR_MAX_TEAMS, team_names: &TEAM_NAMES, team_colours: &TEAM_COLOURS, roles: Some(&ROLE_NAMES), role_colours: None },
    }
}
const TWO_COLOURS: &[&str] = &[TEAM_COLOURS[0], TEAM_COLOURS[1]];

/// The variant a settings value names, classic unless it is the timed block or the chase (`rnrVariant`).
pub fn rnr_variant(value: Option<&str>) -> &'static str {
    match value {
        Some(RNR_TIMED) => RNR_TIMED,
        Some(RNR_CHASE) => RNR_CHASE,
        _ => RNR_CLASSIC,
    }
}

/// Whether a variant plays two sides against a time limit, not classic teams (`rnrSided`).
pub fn rnr_sided(variant: &str) -> bool {
    rnr_variant(Some(variant)) != RNR_CLASSIC
}

/// How many classic teams `count` trucks make: one for every two, at least two, four at most (`rnrTeamCount`).
pub fn rnr_team_count(count: usize) -> u32 {
    (count.div_ceil(RNR_TEAM_SIZE) as u32).clamp(2, RNR_MAX_TEAMS)
}

fn role_of(pick: Option<&TeamPick>) -> Option<u32> {
    pick.and_then(|p| p.role).filter(|&r| r == RACER || r == BLOCKER)
}

/// The teams and roles of `count` trucks, the player's (truck 0) first (`rnrTeams`). `picks[i]` comes from the
/// Computer Opponents dialog; the trucks with none are filled in, truck 0 as a blocker with `player_blocks`.
#[allow(clippy::needless_range_loop)] // by index, as the JS, over several arrays at once
pub fn rnr_teams(count: usize, player_blocks: bool, variant: &str, picks: &[Option<TeamPick>]) -> (Vec<u32>, Vec<u32>) {
    let pick = |i: usize| picks.get(i).and_then(|p| p.as_ref());
    let wanted = |i: usize| role_of(pick(i)).or(if i == 0 { Some(if player_blocks { BLOCKER } else { RACER }) } else { None });
    match rnr_variant(Some(variant)) {
        RNR_CHASE => {
            let roles = chase_roles(count, player_blocks, picks);
            return (roles.clone(), roles);
        }
        RNR_TIMED => {
            let mut roles: Vec<Option<u32>> = (0..count).map(|i| role_of(pick(i))).collect();
            let any_pick = roles.iter().any(Option::is_some);
            if count > 0 && roles[0].is_none() {
                roles[0] = wanted(0);
            }
            let mut sizes = [0u32; 2];
            for r in roles.iter().flatten() {
                sizes[*r as usize] += 1;
            }
            let first = roles.first().copied().flatten().unwrap_or(RACER);
            for i in 1..count {
                if roles[i].is_some() {
                    continue;
                }
                let role = if any_pick {
                    if sizes[RACER as usize] <= sizes[BLOCKER as usize] { RACER } else { BLOCKER }
                } else if i % 2 == 0 {
                    first
                } else {
                    1 - first
                };
                roles[i] = Some(role);
                sizes[role as usize] += 1;
            }
            let roles: Vec<u32> = roles.into_iter().map(|r| r.unwrap_or(RACER)).collect();
            return (roles.clone(), roles);
        }
        _ => {}
    }
    let picked_team = |i: usize| pick(i).and_then(|p| p.team).filter(|&t| t < RNR_MAX_TEAMS);
    let mut team_count = rnr_team_count(count);
    for i in 0..count {
        if let Some(t) = picked_team(i) {
            team_count = team_count.max(t + 1);
        }
    }
    let mut teams: Vec<Option<u32>> = vec![None; count];
    let mut roles_set: Vec<Option<u32>> = vec![None; count];
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); team_count as usize];
    for i in 0..count {
        if let Some(t) = picked_team(i) {
            teams[i] = Some(t);
            members[t as usize].push(i);
        }
    }
    // A team lacks a role while none of its members has it or means to take it.
    let lacks = |members: &Vec<Vec<usize>>, roles: &[Option<u32>], team: usize, role: u32| !members[team].iter().any(|&j| roles[j].or(wanted(j)) == Some(role));
    for i in 0..count {
        if teams[i].is_some() {
            continue;
        }
        let want = wanted(i);
        let mut best: Option<usize> = None;
        for team in 0..team_count as usize {
            if let Some(w) = want {
                if !lacks(&members, &roles_set, team, w) {
                    continue;
                }
            }
            if best.is_none_or(|b| members[team].len() < members[b].len()) {
                best = Some(team);
            }
        }
        let best = best.unwrap_or_else(|| (0..members.len()).fold(0, |b, team| if members[team].len() < members[b].len() { team } else { b }));
        teams[i] = Some(best as u32);
        members[best].push(i);
    }
    let teams: Vec<u32> = teams.into_iter().map(|t| t.unwrap_or(0)).collect();
    for i in 0..count {
        let role = match wanted(i) {
            Some(r) => r,
            None if lacks(&members, &roles_set, teams[i] as usize, RACER) => RACER,
            None => BLOCKER,
        };
        roles_set[i] = Some(role);
    }
    (teams, roles_set.into_iter().map(|r| r.unwrap_or(BLOCKER)).collect())
}

/// The chase's roles (`chaseRoles`): exactly one suspect (RACER), the rest cops. The first truck picked Suspect is it;
/// with none, truck 0 unless `player_cops`, then the first computer truck left on Auto (the first computer truck when
/// every one is picked Cop).
pub fn chase_roles(count: usize, player_cops: bool, picks: &[Option<TeamPick>]) -> Vec<u32> {
    let mut roles = vec![BLOCKER; count];
    if count == 0 {
        return roles;
    }
    let pick = |i: usize| picks.get(i).and_then(|p| p.as_ref());
    let mut suspect = (0..count.min(picks.len())).find(|&i| role_of(pick(i)) == Some(RACER));
    if suspect.is_none() && !player_cops && role_of(pick(0)) != Some(BLOCKER) {
        suspect = Some(0);
    }
    let suspect = suspect.or_else(|| (1..count).find(|&i| role_of(pick(i)).is_none())).unwrap_or(if count > 1 { 1 } else { 0 });
    roles[suspect] = RACER;
    roles
}

/// A bust or a block told by the runtime: its kind ("bust", "block", "roll"), the truck that made it and the racer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RnrEvent {
    pub kind: &'static str,
    pub by: i64,
    pub racer: i64,
}

impl RnrEvent {
    pub fn to_value(self) -> Value {
        json!({ "kind": self.kind, "by": self.by, "racer": self.racer })
    }
}

/// A chase's bust state (`createChase`): each truck's busts, when the next may be scored, the last bust, the count.
#[derive(Debug, Clone, PartialEq)]
pub struct Chase {
    pub busts: Vec<f64>,
    pub cool_until: f64,
    pub event: Option<RnrEvent>,
    pub events: u32,
}

pub fn create_chase(count: usize) -> Chase {
    Chase { busts: vec![0.0; count], cool_until: 0.0, event: None, events: 0 }
}

fn flat(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// One chase step at `clock` (`chaseBust`): unless the cooldown runs or the suspect is home, the cop nearest the
/// suspect within `CHASE_BUST_FT` (ground distance) busts it.
pub fn chase_bust(chase: &mut Chase, clock: f64, roles: &[u32], positions: &[Option<[f64; 3]>], suspect_home: bool) -> Option<RnrEvent> {
    if suspect_home || clock < chase.cool_until {
        return None;
    }
    let suspect = roles.iter().position(|&r| r == RACER)?;
    let at = positions.get(suspect).copied().flatten()?;
    let (mut by, mut best) = (None, f64::INFINITY);
    for (i, &role) in roles.iter().enumerate() {
        let Some(p) = positions.get(i).copied().flatten().filter(|_| role == BLOCKER) else { continue };
        let d = flat(&p, &at);
        if d < CHASE_BUST_FT && d < best {
            best = d;
            by = Some(i);
        }
    }
    let by = by?;
    chase.busts[by] += CHASE_BUST_POINTS;
    chase.cool_until = clock + CHASE_COOLDOWN_S;
    let e = RnrEvent { kind: "bust", by: by as i64, racer: suspect as i64 };
    chase.event = Some(e);
    chase.events += 1;
    Some(e)
}

/// A truck's race row as the rules read it: finished, its race time and its place (infinite when it has none).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaceRow {
    pub finished: bool,
    pub race_time: f64,
    pub place: f64,
}

/// Whether a racer has finished (`racerHome`): the race is then over.
pub fn racer_home(roles: &[u32], trucks: &[RaceRow]) -> bool {
    roles.iter().enumerate().any(|(i, &r)| r == RACER && trucks.get(i).is_some_and(|t| t.finished))
}

/// The classic teams in order, best first (`rnrTeamOrder`): the first racer home's, then the others by their racer's
/// race (one home by its time, ahead of those racing, those by place); a team with no racer last.
pub fn rnr_team_order(teams: &[u32], roles: &[u32], trucks: &[RaceRow]) -> Vec<u32> {
    let mut best: Vec<(u32, (f64, f64))> = Vec::new();
    for &t in teams {
        if !best.iter().any(|(team, _)| *team == t) {
            best.push((t, (2.0, 0.0)));
        }
    }
    for (i, &role) in roles.iter().enumerate() {
        if role != RACER {
            continue;
        }
        let row = trucks.get(i);
        let key = if row.is_some_and(|r| r.finished) { (0.0, row.map_or(0.0, |r| r.race_time)) } else { (1.0, row.map_or(f64::INFINITY, |r| r.place)) };
        if let Some(entry) = best.iter_mut().find(|(team, _)| *team == teams[i]) {
            let now = entry.1;
            if key.0 < now.0 || (key.0 == now.0 && key.1 < now.1) {
                entry.1 = key;
            }
        }
    }
    best.sort_by(|a, b| {
        let d = (a.1 .0 - b.1 .0).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal);
        d.then_with(|| (a.1 .1).partial_cmp(&b.1 .1).unwrap_or(std::cmp::Ordering::Equal)).then_with(|| a.0.cmp(&b.0))
    });
    best.into_iter().map(|(t, _)| t).collect()
}

/// The winning team (`rnrWinner`): sided, the Racers once one is home, else the Blockers; classic, the team first in
/// `rnr_team_order`.
pub fn rnr_winner(roles: &[u32], trucks: &[RaceRow], teams: &[u32], variant: &str) -> u32 {
    if rnr_sided(variant) {
        return if racer_home(roles, trucks) { RACER } else { BLOCKER };
    }
    rnr_team_order(teams, roles, trucks).first().copied().unwrap_or(0)
}

/// Each truck's place, the winning side first (`rnrPlaces`). Sided: racers by their finish, blockers by race place
/// (a chase's cops by their busts, most first). Classic: the teams in `rnr_team_order`, racer ahead of blocker.
pub fn rnr_places(teams: &[u32], roles: &[u32], trucks: &[RaceRow], variant: &str, busts: Option<&[f64]>) -> Vec<u32> {
    let v = rnr_variant(Some(variant));
    let classic = v == RNR_CLASSIC;
    let chase = v == RNR_CHASE;
    let winner = rnr_winner(roles, trucks, teams, variant);
    let team_rank: Vec<(u32, usize)> = if classic { rnr_team_order(teams, roles, trucks).into_iter().enumerate().map(|(k, t)| (t, k)).collect() } else { Vec::new() };
    let rank = |t: u32| team_rank.iter().find(|(team, _)| *team == t).map_or(0.0, |(_, k)| *k as f64);
    let row = |i: usize| trucks.get(i).copied().unwrap_or(RaceRow { finished: false, race_time: 0.0, place: f64::INFINITY });
    let done = |i: usize| roles[i] == RACER && row(i).finished;
    let key = |i: usize| -> [f64; 3] {
        if classic {
            [rank(teams[i]), if roles[i] == RACER { 0.0 } else { 1.0 }, if done(i) { row(i).race_time } else { row(i).place }]
        } else if chase && roles[i] == BLOCKER {
            [if roles[i] == winner { 0.0 } else { 1.0 }, 0.0, -busts.and_then(|b| b.get(i).copied()).unwrap_or(0.0)]
        } else {
            [if roles[i] == winner { 0.0 } else { 1.0 }, if done(i) { 0.0 } else { 1.0 }, if done(i) { row(i).race_time } else { row(i).place }]
        }
    };
    let mut order: Vec<usize> = (0..roles.len()).collect();
    order.sort_by(|&i, &j| {
        let (a, b) = (key(i), key(j));
        // The JS sorts by differences: an infinite place against another is a tie (NaN), so the entry order decides.
        let cmp = |x: f64, y: f64| {
            let d = x - y;
            if d < 0.0 {
                std::cmp::Ordering::Less
            } else if d > 0.0 {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        };
        cmp(a[0], b[0]).then(cmp(a[1], b[1])).then(cmp(a[2], b[2])).then(i.cmp(&j))
    });
    let mut places = vec![0u32; order.len()];
    for (k, &i) in order.iter().enumerate() {
        places[i] = k as u32 + 1;
    }
    places
}

/// The team places (1 the winner), by team, from `rnr_places` (`rnrTeamPlaces`), in place order.
pub fn rnr_team_places(teams: &[u32], places: &[u32]) -> Vec<(u32, u32)> {
    let mut best: Vec<(u32, u32)> = Vec::new();
    for (i, &t) in teams.iter().enumerate() {
        match best.iter_mut().find(|(team, _)| *team == t) {
            Some(e) => e.1 = e.1.min(places[i]),
            None => best.push((t, places[i])),
        }
    }
    best.sort_by_key(|&(_, p)| p);
    best.into_iter().enumerate().map(|(k, (t, _))| (t, k as u32 + 1)).collect()
}

/// A truck as the blockers see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldTruck {
    pub index: usize,
    pub team: u32,
    pub role: u32,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub speed: f64,
    /// A racer's place among the racers (infinite: none).
    pub place: f64,
    pub finished: bool,
}

/// The racer a blocker at `pos` goes for: the nearest still racing not of its own team (`blockTarget`).
pub fn block_target<'a>(team: u32, pos: &[f64; 3], racers: &[&'a FieldTruck]) -> Option<&'a FieldTruck> {
    let mut best: Option<&FieldTruck> = None;
    let mut best_d = f64::INFINITY;
    for r in racers {
        if r.team == team || r.finished {
            continue;
        }
        let d = (r.pos[0] - pos[0]).hypot(r.pos[2] - pos[2]);
        if d < best_d {
            best_d = d;
            best = Some(r);
        }
    }
    best
}

/// The places shown while the race runs (`racerPlaces`): the racers alone, 1 to their count, in the order of the
/// race's own places; a blocker has none.
pub fn racer_places(roles: &[u32], race_places: &[f64]) -> Vec<Option<u32>> {
    let mut racers: Vec<usize> = (0..roles.len()).filter(|&i| roles[i] == RACER).collect();
    racers.sort_by(|&i, &j| {
        let (a, b) = (race_places.get(i).copied().unwrap_or(f64::INFINITY), race_places.get(j).copied().unwrap_or(f64::INFINITY));
        a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal).then(i.cmp(&j))
    });
    let mut places = vec![None; roles.len()];
    for (k, &i) in racers.iter().enumerate() {
        places[i] = Some(k as u32 + 1);
    }
    places
}

/// The truck whose times a truck's HUD shows: its own, or a classic blocker's its team's racer's (`timingTruck`).
pub fn timing_truck(index: usize, teams: &[u32], roles: &[u32], variant: &str) -> usize {
    if roles.get(index) == Some(&RACER) || rnr_sided(variant) {
        return index;
    }
    (0..roles.len()).find(|&i| roles[i] == RACER && teams.get(i) == teams.get(index)).unwrap_or(index)
}

/// The truck of another team blocking `racer` (`blockingTruck`): the nearest within `PINNED_FT`, or within
/// `BLOCKING_FT` while the racer is held under `HELD_FT_S`.
pub fn blocking_truck<'a>(racer: &FieldTruck, trucks: &'a [FieldTruck]) -> Option<&'a FieldTruck> {
    let mut best: Option<&FieldTruck> = None;
    let mut best_d = f64::INFINITY;
    for t in trucks {
        if t.index == racer.index || t.team == racer.team {
            continue;
        }
        let d = flat(&t.pos, &racer.pos);
        let blocking = d < PINNED_FT || (d < BLOCKING_FT && racer.speed < HELD_FT_S);
        if blocking && d < best_d {
            best_d = d;
            best = Some(t);
        }
    }
    best
}

/// What blocker `index` goes for (`blockerTarget`): the truck blocking its own team's racer first; else the leading
/// racer of another team still racing, or a nearer one when the lead is past `LEAD_FAR_FT`.
pub fn blocker_target(index: usize, trucks: &[FieldTruck]) -> Option<&FieldTruck> {
    let me = &trucks[index];
    if let Some(own) = trucks.iter().find(|t| t.role == RACER && t.team == me.team && !t.finished) {
        if let Some(pest) = blocking_truck(own, trucks).filter(|p| p.index != index) {
            return Some(pest);
        }
    }
    let racers: Vec<&FieldTruck> = trucks.iter().filter(|t| t.role == RACER && t.team != me.team && !t.finished).collect();
    let first = *racers.first()?;
    let lead = racers.iter().skip(1).fold(first, |a, b| if b.place < a.place { b } else { a });
    let near = block_target(me.team, &me.pos, &racers);
    let lead_d = flat(&lead.pos, &me.pos);
    if let Some(n) = near {
        if n.index != lead.index && lead_d > LEAD_FAR_FT && flat(&n.pos, &me.pos) < lead_d * CLOSER_SHARE {
            return Some(n);
        }
    }
    Some(lead)
}

/// A blocker's hit on a racer: when they touched, and the racer's speed then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub at: f64,
    pub speed: f64,
}

/// Whether a blocker's hit on a racer came off (`blockOutcome`): "roll" when the racer is over, "block" when a racer
/// doing `BLOCK_FROM_FT_S` is held under `BLOCK_TO_FT_S`, "expired" past the window, else none yet.
pub fn block_outcome(hit: &Hit, racer_speed: f64, racer_up: f64, now: f64) -> Option<&'static str> {
    if racer_up < ROLLED_UP {
        return Some("roll");
    }
    if hit.speed >= BLOCK_FROM_FT_S && racer_speed < BLOCK_TO_FT_S {
        return Some("block");
    }
    if now - hit.at > BLOCK_WINDOW_S {
        return Some("expired");
    }
    None
}

/// Whether truck `a` blocking truck `b` counts: a blocker on a racer it races against (`blocksRacer`).
pub fn blocks_racer(a: usize, b: usize, teams: &[u32], roles: &[u32]) -> bool {
    roles[a] == BLOCKER && roles[b] == RACER && teams[a] != teams[b]
}

/// Where a blocker meets its target: ahead of it by the distance over 90 ft/s, at most 2 s (`interceptPoint`).
pub fn intercept_point(pos: &[f64; 3], target: &FieldTruck) -> [f64; 3] {
    let d = (target.pos[0] - pos[0]).hypot(target.pos[2] - pos[2]);
    let lead = (d / 90.0).min(2.0);
    [target.pos[0] + target.vel[0] * lead, target.pos[1], target.pos[2] + target.vel[2] * lead]
}

// ---- Over the network (docs/EXTENSIONS.md) ----

fn nums(v: &[Value]) -> Vec<Value> {
    v.to_vec()
}

fn event_with(e: &Value, f: &dyn Fn(i64) -> i64) -> Value {
    let mut out = e.as_object().cloned().unwrap_or_default();
    for k in ["by", "racer"] {
        let i = out.get(k).and_then(Value::as_f64).unwrap_or(-1.0) as i64;
        out.insert(k.into(), Value::from(f(i)));
    }
    Value::Object(out)
}

fn int_or(v: Option<&Value>, d: f64) -> f64 {
    v.and_then(Value::as_f64).filter(|x| x.is_finite()).unwrap_or(d)
}

/// The owner's state for the room, truck indexes as vehicle numbers (`rnrToWire`).
pub fn rnr_to_wire(s: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Value {
    let arr = |k: &str| s.get(k).and_then(Value::as_array).map(|a| nums(a)).unwrap_or_default();
    let mut out = json!({
        "teams": by_vehicle(&arr("teams"), vehicle_of),
        "roles": by_vehicle(&arr("roles"), vehicle_of),
        "over": s.get("over").and_then(Value::as_bool).unwrap_or(false),
        "variant": rnr_variant(s.get("variant").and_then(Value::as_str)),
        "events": int_or(s.get("events"), 0.0) as i64,
        "event": s.get("event").filter(|e| e.is_object()).map_or(Value::Null, |e| event_with(e, &|i| vehicle_index(i, vehicle_of) as i64)),
    });
    if let Some(b) = s.get("busts").and_then(Value::as_array) {
        out["busts"] = by_vehicle(b, vehicle_of);
        out["coolUntil"] = Value::from(int_or(s.get("coolUntil"), 0.0));
    }
    out
}

/// The owner's state back in this machine's truck order (`rnrFromWire`).
pub fn rnr_from_wire(d: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Value {
    let mut out = json!({
        "teams": from_vehicles(d.get("teams"), local_of, count, Value::from(0)),
        "roles": from_vehicles(d.get("roles"), local_of, count, Value::from(BLOCKER)),
        "over": d.get("over").and_then(Value::as_bool).unwrap_or(false),
        "variant": rnr_variant(d.get("variant").and_then(Value::as_str)),
        "events": int_or(d.get("events"), 0.0) as i64,
        "event": d.get("event").filter(|e| e.is_object()).map_or(Value::Null, |e| event_with(e, &|v| local_index(v.max(0) as u32, local_of))),
    });
    if d.get("busts").is_some_and(|b| !b.is_null()) {
        out["busts"] = Value::from(from_vehicles(d.get("busts"), local_of, count, Value::from(0)));
        out["coolUntil"] = Value::from(int_or(d.get("coolUntil"), 0.0));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(finished: bool, race_time: f64, place: f64) -> RaceRow {
        RaceRow { finished, race_time, place }
    }
    fn pick(team: Option<u32>, role: Option<u32>) -> Option<TeamPick> {
        Some(TeamPick { team, role })
    }

    // tests/party-modes.test.mjs "Race & Rumble, timed block: two sides, Racers and Blockers; the first racer home
    // wins for the Racers, else the Blockers"
    #[test]
    fn timed_block() {
        let (teams, roles) = rnr_teams(6, false, RNR_TIMED, &[]);
        assert_eq!(roles, [RACER, BLOCKER, RACER, BLOCKER, RACER, BLOCKER]);
        assert_eq!(teams, roles, "the side is the role");
        assert_eq!(rnr_teams(5, true, RNR_TIMED, &[]).1, [BLOCKER, RACER, BLOCKER, RACER, BLOCKER], "the player may block");
        assert_eq!(rnr_teams(4, false, RNR_TIMED, &[None, pick(None, Some(RACER)), None, None]).1, [RACER, RACER, BLOCKER, BLOCKER]);
        let mut trucks = vec![row(false, 0.0, 2.0), row(false, 0.0, 1.0), row(false, 0.0, 3.0), row(false, 0.0, 4.0), row(false, 0.0, 6.0), row(false, 0.0, 5.0)];
        assert!(!racer_home(&roles, &trucks));
        assert_eq!(rnr_winner(&roles, &trucks, &teams, RNR_TIMED), BLOCKER);
        trucks[2] = row(true, 290.0, 3.0);
        assert!(racer_home(&roles, &trucks));
        assert_eq!(rnr_winner(&roles, &trucks, &teams, RNR_TIMED), RACER);
        let places = rnr_places(&teams, &roles, &trucks, RNR_TIMED, None);
        assert_eq!(places, [2, 4, 1, 5, 3, 6]);
        assert_eq!(rnr_team_places(&teams, &places), [(RACER, 1), (BLOCKER, 2)]);
        let a = FieldTruck { index: 2, team: RACER, role: RACER, pos: [50.0, 0.0, 0.0], vel: [0.0; 3], speed: 0.0, place: 1.0, finished: false };
        let b = FieldTruck { index: 0, pos: [500.0, 0.0, 0.0], ..a };
        assert_eq!(block_target(BLOCKER, &[0.0; 3], &[&a, &b]).unwrap().index, 2);
    }

    // tests/party-modes.test.mjs "Race & Rumble, classic: teams of a racer and a blocker; the first racer home wins it
    // for its team"
    #[test]
    fn classic_teams() {
        let (teams, roles) = rnr_teams(6, false, RNR_CLASSIC, &[]);
        assert_eq!(teams, [0, 1, 2, 0, 1, 2]);
        assert_eq!(roles, [RACER, RACER, RACER, BLOCKER, BLOCKER, BLOCKER]);
        let picked = rnr_teams(4, false, RNR_CLASSIC, &[pick(Some(1), Some(BLOCKER)), pick(Some(1), Some(RACER)), None, None]);
        assert_eq!(picked, (vec![1, 1, 0, 0], vec![BLOCKER, RACER, RACER, BLOCKER]));
        assert_eq!(rnr_teams(8, false, RNR_CLASSIC, &[]).0.iter().filter(|&&t| t == 3).count(), 2);
        let trucks = [row(false, 0.0, 3.0), row(true, 300.0, 1.0), row(false, 0.0, 2.0), row(false, 0.0, 4.0), row(false, 0.0, 6.0), row(false, 0.0, 5.0)];
        assert_eq!(rnr_winner(&roles, &trucks, &teams, RNR_CLASSIC), 1);
        assert_eq!(rnr_places(&teams, &roles, &trucks, RNR_CLASSIC, None), [5, 1, 3, 6, 2, 4]);
        let ft = |index, team, role, x| FieldTruck { index, team, role, pos: [x, 0.0, 0.0], vel: [0.0; 3], speed: 0.0, place: f64::INFINITY, finished: false };
        let mut field = vec![ft(0, 0, RACER, 0.0), ft(1, 1, RACER, 400.0), ft(2, 0, BLOCKER, 100.0), ft(3, 1, BLOCKER, 40.0)];
        assert_eq!(blocker_target(2, &field).unwrap().index, 3, "the enemy blocker on its racer, and nearer: fight it");
        field[3].pos = [1000.0, 0.0, 0.0];
        assert_eq!(blocker_target(2, &field).unwrap().index, 1);
        assert_eq!(blocker_target(3, &field).unwrap().index, 0);
    }

    // tests/party-modes.test.mjs "Chase: exactly one suspect, from the dialog or the player; the rest are cops"
    #[test]
    fn chase_has_one_suspect() {
        assert_eq!(rnr_teams(4, false, RNR_CHASE, &[]).1, [RACER, BLOCKER, BLOCKER, BLOCKER]);
        assert_eq!(rnr_teams(4, true, RNR_CHASE, &[]).1, [BLOCKER, RACER, BLOCKER, BLOCKER]);
        assert_eq!(rnr_teams(4, false, RNR_CHASE, &[None, None, pick(None, Some(RACER)), None]).1, [BLOCKER, BLOCKER, RACER, BLOCKER]);
        assert_eq!(rnr_teams(4, false, RNR_CHASE, &[None, pick(None, Some(RACER)), pick(None, Some(RACER)), None]).1, [BLOCKER, RACER, BLOCKER, BLOCKER]);
        assert_eq!(rnr_teams(3, true, RNR_CHASE, &[None, pick(None, Some(BLOCKER)), None]).1, [BLOCKER, BLOCKER, RACER]);
        let (teams, roles) = rnr_teams(3, false, RNR_CHASE, &[]);
        assert_eq!(teams, roles);
        let mut s = Map::new();
        s.insert("variant".into(), Value::from("chase"));
        let picker = rnr_team_picker(&s);
        assert_eq!((picker.teams, picker.roles.unwrap().len()), (0, 2));
        assert_eq!(picker.roles.unwrap()[RACER as usize], "Suspect");
    }

    // tests/party-modes.test.mjs "Chase: a cop within 30 ft busts the suspect, the nearest credited, none for 3 s
    // after; the suspect home in time wins"
    #[test]
    fn chase_busts() {
        assert_eq!((CHASE_BUST_FT, CHASE_COOLDOWN_S), (30.0, 3.0));
        let roles = [RACER, BLOCKER, BLOCKER];
        let mut chase = create_chase(3);
        let p = |a: f64, b: f64| [Some([0.0, 0.0, 0.0]), Some([a, 0.0, 0.0]), Some([b, 0.0, 0.0])];
        assert_eq!(chase_bust(&mut chase, 1.0, &roles, &p(31.0, 500.0), false), None);
        assert_eq!(chase_bust(&mut chase, 1.0, &roles, &p(29.0, 20.0), false), Some(RnrEvent { kind: "bust", by: 2, racer: 0 }));
        assert_eq!(chase_bust(&mut chase, 3.9, &roles, &p(5.0, 20.0), false), None);
        assert_eq!(chase_bust(&mut chase, 4.0, &roles, &p(5.0, 20.0), false).unwrap().by, 1);
        assert_eq!(chase_bust(&mut chase, 9.0, &roles, &p(5.0, 20.0), true), None);
        chase_bust(&mut chase, 9.0, &roles, &p(50.0, 20.0), false);
        assert_eq!(chase.busts, [0.0, 1.0, 2.0]);
        let mut trucks = [row(false, 0.0, 1.0), row(false, 0.0, 2.0), row(false, 0.0, 3.0)];
        assert_eq!(rnr_winner(&roles, &trucks, &roles, RNR_CHASE), BLOCKER);
        assert_eq!(rnr_places(&roles, &roles, &trucks, RNR_CHASE, Some(&chase.busts)), [3, 2, 1]);
        trucks[0] = row(true, 250.0, 1.0);
        assert_eq!(rnr_winner(&roles, &trucks, &roles, RNR_CHASE), RACER);
        assert_eq!(rnr_places(&roles, &roles, &trucks, RNR_CHASE, Some(&chase.busts)), [1, 3, 2]);
    }

    // tests/net-extension.test.mjs "Race & Rumble: teams, roles and a blocker's cheer reach another machine in its
    // order": the owner's machine has vehicles 3, 1, 2 as its trucks 0, 1, 2; the follower's has 1, 2, 3.
    #[test]
    fn teams_roles_and_a_cheer_reach_another_machine_in_its_order() {
        let (owner, follower) = ([3u32, 1, 2], [1u32, 2, 3]);
        let state = json!({ "teams": [0, 1, 0], "roles": [0, 1, 1], "over": false, "variant": "classic", "events": 2, "event": { "kind": "cheer", "by": 1, "racer": 0 } });
        let wire: Value = serde_json::from_str(&rnr_to_wire(&state, &|i| owner[i]).to_string()).unwrap();
        let got = rnr_from_wire(&wire, &|v| follower.iter().position(|&x| x == v), 3);
        assert_eq!(got["teams"], json!([1, 0, 0]));
        assert_eq!(got["roles"], json!([1, 1, 0]));
        assert_eq!((got["event"]["by"].clone(), got["event"]["racer"].clone()), (json!(0), json!(2)));
        assert!(got.get("busts").is_none(), "no busts outside the chase");
    }
}
