//! The race-facing extension adapter, ported from OpenMTM2 `src/game/extensions/race-loader.js`. The race screen calls
//! these generic functions; each mode's details are its entry of `ADAPTERS` (here `adapter_of`). A mode's state is
//! the JSON its runtime's `view` returns (`omc-sim` `extensions`), with its `mode`, as the JS's plain objects.
//!
//! An entry may give: `prepare` (the race data: the replay-safe `dress` and the simulation's payload), the labels over
//! the trucks and their colours, the map's marks, the arrow's truck, the finder's target, the result time, the HUD's
//! rows, messages and sounds, and the state over the network. Ported so far: Race & Rumble's (Time Attack has none:
//! the race screen drives it).

use super::race_rumble::{
    self as rnr, rnr_from_wire, rnr_teams, rnr_to_wire, rnr_variant, timing_truck, BLOCKER, CHASE_BUST_FT, CHASE_COLOURS, CHASE_ROLE_NAMES, RACER,
    RNR_CHASE, RNR_TIMED, ROLE_NAMES, SIDE_NAMES,
};
use super::teams::{TEAM_COLOURS, TEAM_NAMES};
use super::{extension_by_id, Manifest, TeamPick};
use crate::catalog::CatalogTrack;
use crate::race_setup::format_race_time;
use serde_json::{json, Map, Value};

/// The translator: a tag and its `<<n>>` arguments (`t`).
pub type Tr<'a> = &'a dyn Fn(&str, &[&str]) -> String;

/// What `prepare` is given (`ctx`): the entrants (their names and whether each is the player), the race's length, the
/// mode's own settings and the dialog's picks.
pub struct PrepareCtx<'a> {
    pub entrants: usize,
    pub length: u32,
    pub settings: &'a Map<String, Value>,
    pub picks: Option<&'a [Option<TeamPick>]>,
}

/// A mode's race data (`prepareExtensionRace`'s `{ id, dress, simulation }`; Race & Rumble starts from the grid and
/// brings no course or walls of its own).
#[derive(Debug, Clone, PartialEq)]
pub struct ExtensionRace {
    pub id: &'static str,
    /// What the scene and a replay draw again (plain data).
    pub dress: Value,
    /// The simulation's payload (`init.extension`).
    pub simulation: Value,
}

/// Where the checkpoint finder points (`finderTarget`): the checkpoints, nowhere, or a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finder {
    Checkpoints,
    Hidden,
    At([f64; 3]),
}

/// A truck's colour and marker on the map (`{ color, marker? }`).
#[derive(Debug, Clone, PartialEq)]
pub struct MapMark {
    pub color: String,
    pub arrow: bool,
}

/// A HUD sound from a truck (`{ kind: "horn" | "yeehaw", truck }`).
#[derive(Debug, Clone, PartialEq)]
pub struct HudSound {
    pub kind: &'static str,
    pub truck: usize,
}

/// What the HUD keeps between frames for the adapter (`previous`: `events`, `phase`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HudMemory {
    pub events: i64,
    pub phase: Option<&'static str>,
}

/// The HUD's rows (`None` keeps the race's own board), the messages and sounds, and the memory for the next frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HudView {
    pub rows: Option<Vec<Vec<String>>>,
    pub flashes: Vec<String>,
    pub sounds: Vec<HudSound>,
    pub memory: HudMemory,
}

/// A truck's row of the race as the HUD adapter reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HudRaceTruck {
    pub place: u32,
    pub lap: u32,
    pub lap_time: f64,
    pub best: f64,
    pub finished: bool,
    pub race_time: f64,
    /// The mode's score for the truck (`race.trucks[i].score`, the runtime's `score`).
    pub score: f64,
}

/// The race as the HUD adapter reads it (`race`): its laps, clock, gap (`lead` or not, seconds) and trucks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HudRace {
    /// The countdown is over (`race.started`).
    pub started: bool,
    pub laps: u32,
    pub clock: f64,
    pub gap: Option<(bool, f64)>,
    pub trucks: Vec<HudRaceTruck>,
}

/// The modes with an adapter (`ADAPTERS`).
fn adapter_of(id: &str) -> Option<&'static str> {
    ["race-rumble", "freestyle", "hockey", "soccer", "tag", "cops-robbers", "combat", "deathmatch"].into_iter().find(|&a| a == id)
}

fn mode_of(state: &Value) -> &str {
    state.get("mode").and_then(Value::as_str).unwrap_or("")
}

fn u32s(state: &Value, key: &str) -> Vec<u32> {
    state.get(key).and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as u32).collect()).unwrap_or_default()
}

/// The extension a race plays: the mode when the track takes it (`resolveRaceExtension`).
pub fn resolve_race_extension(id: &str, track: &CatalogTrack) -> Option<&'static Manifest> {
    extension_by_id(id).filter(|e| (e.accepts_track)(track))
}

/// Whether an extension plays on the track's own race (`extensionKeepsRace`).
pub fn extension_keeps_race(extension: Option<&Manifest>) -> bool {
    extension.is_some_and(|e| e.keeps_race)
}

/// The mode's race data after the track has loaded (`prepareExtensionRace`); `None` for a mode without an adapter.
pub fn prepare_extension_race(extension: Option<&Manifest>, ctx: &PrepareCtx<'_>) -> Option<ExtensionRace> {
    let e = extension?;
    match adapter_of(e.id)? {
        "race-rumble" => {
            let variant = rnr_variant(ctx.settings.get("variant").and_then(Value::as_str));
            let (teams, roles) = rnr_teams(ctx.entrants, ctx.settings.get("blocker").and_then(Value::as_bool).unwrap_or(false), variant, ctx.picks.unwrap_or(&[]));
            let mut dress = json!({ "mode": e.id, "variant": variant, "teams": teams, "roles": roles });
            // A chase hangs the red arrow over the suspect.
            if variant == RNR_CHASE {
                dress["marker"] = Value::from(CHASE_COLOURS[RACER as usize]);
            }
            let simulation = json!({ "mode": e.id, "variant": variant, "teams": teams, "roles": roles, "laps": ctx.length, "minutes": ctx.settings.get("minutes").cloned().unwrap_or(Value::Null) });
            Some(ExtensionRace { id: e.id, dress, simulation })
        }
        "freestyle" => Some(super::freestyle_race::prepare(e, ctx)),
        "combat" => Some(super::combat_race::prepare_combat(e, ctx)),
        // Hockey and Soccer need the track (`prepare_extension_race_on`); Tag and Cops & Robbers do not.
        "hockey" | "soccer" | "tag" | "cops-robbers" => super::party_race::prepare(e, ctx, None, &mut || 0.5).ok().map(|(r, _)| r),
        _ => None,
    }
}

/// `prepareExtensionRace` with what a mode reads of the track (Hockey's rink, Soccer's pitch) and its draw for the
/// teams, and what it changes of the race besides its payload (`party_race::RaceLayout`). A track without the rink or
/// pitch its mode needs is refused with the JS's message.
pub fn prepare_extension_race_on(
    extension: Option<&Manifest>, ctx: &PrepareCtx<'_>, track: Option<&super::party_race::TrackCtx<'_>>, random: &mut dyn FnMut() -> f64,
) -> Result<Option<(ExtensionRace, super::party_race::RaceLayout)>, String> {
    match extension {
        Some(e) if super::party_race::MODES.contains(&e.id) => super::party_race::prepare(e, ctx, track, random).map(Some),
        _ => Ok(prepare_extension_race(extension, ctx).map(|r| (r, Default::default()))),
    }
}

/// The names over the trucks (`extensionTruckLabels`): `base(index)` the race's own label's lines (none with the
/// names off). Race & Rumble adds each truck's role under it; with no label its driver's name alone.
pub fn extension_truck_labels(state: Option<&Value>, names: &[String], base: &dyn Fn(usize) -> Option<Vec<String>>) -> Vec<Option<Vec<String>>> {
    let own = || (0..names.len()).map(base).collect();
    let Some(state) = state else { return own() };
    match mode_of(state) {
        "combat" | "deathmatch" => super::combat_race::labels(state, names.len(), base),
        "race-rumble" => {
            let roles = u32s(state, "roles");
            let role_names = if state.get("variant").and_then(Value::as_str) == Some(RNR_CHASE) { CHASE_ROLE_NAMES } else { ROLE_NAMES };
            (0..names.len())
                .map(|i| match base(i) {
                    Some(mut lines) => {
                        lines.push(role_names[roles.get(i).copied().unwrap_or(BLOCKER) as usize].to_string());
                        Some(lines)
                    }
                    None => Some(vec![names[i].clone()]),
                })
                .collect()
        }
        "hockey" | "soccer" | "cops-robbers" => super::party_race::labels(state, names, base),
        _ => own(),
    }
}

/// The labels' colours (`extensionTruckMarks`), `#rrggbb`, none for a truck the mode does not colour.
pub fn extension_truck_marks(state: Option<&Value>, count: usize) -> Vec<Option<String>> {
    let Some(state) = state else { return vec![None; count] };
    match mode_of(state) {
        "race-rumble" => {
            let chase = state.get("variant").and_then(Value::as_str) == Some(RNR_CHASE);
            let (roles, teams) = (u32s(state, "roles"), u32s(state, "teams"));
            (0..count)
                .map(|i| Some(if chase { CHASE_COLOURS[roles.get(i).copied().unwrap_or(BLOCKER) as usize] } else { TEAM_COLOURS[teams.get(i).copied().unwrap_or(0) as usize % 4] }.to_string()))
                .collect()
        }
        "hockey" | "soccer" | "cops-robbers" => super::party_race::marks(state, count),
        _ => vec![None; count],
    }
}

/// Each truck's colour and marker on the map (`extensionMapMarks`).
pub fn extension_map_marks(state: Option<&Value>, count: usize) -> Vec<Option<MapMark>> {
    let Some(state) = state else { return vec![None; count] };
    match mode_of(state) {
        "race-rumble" => {
            let chase = state.get("variant").and_then(Value::as_str) == Some(RNR_CHASE);
            let roles = u32s(state, "roles");
            extension_truck_marks(Some(state), count)
                .into_iter()
                .enumerate()
                .map(|(i, c)| c.map(|color| MapMark { color, arrow: chase && roles.get(i) == Some(&RACER) }))
                .collect()
        }
        "hockey" | "soccer" | "tag" | "cops-robbers" => super::party_race::map_marks(state, count),
        _ => vec![None; count],
    }
}

/// Other things a mode marks on the map, `(pos, colour)` (`extensionMapPoints`): the ball games' ball.
pub fn extension_map_points(state: Option<&Value>) -> Vec<([f64; 3], String)> {
    state.map_or_else(Vec::new, super::party_race::map_points)
}

/// The truck the arrow hangs over, or -1 (`extensionMarkerTarget`).
pub fn extension_marker_target(state: Option<&Value>) -> i64 {
    let Some(state) = state else { return -1 };
    match mode_of(state) {
        "race-rumble" if state.get("variant").and_then(Value::as_str) == Some(RNR_CHASE) => u32s(state, "roles").iter().position(|&r| r == RACER).map_or(-1, |i| i as i64),
        "tag" | "cops-robbers" => super::party_race::marker_target(state),
        _ => -1,
    }
}

fn nearest(positions: &[Option<[f64; 3]>], from: [f64; 3], pick: &dyn Fn(usize) -> bool) -> Option<[f64; 3]> {
    let (mut best, mut best_d) = (None, f64::INFINITY);
    for (i, p) in positions.iter().enumerate() {
        let Some(p) = p.filter(|_| pick(i)) else { continue };
        let d = (p[0] - from[0]).hypot(p[2] - from[2]);
        if d < best_d {
            best_d = d;
            best = Some(p);
        }
    }
    best
}

/// Where truck `index`'s finder points, with every truck's position (`extensionFinderTarget`). Race & Rumble: a
/// racer keeps the checkpoints, a blocker points at the nearest racer of another team.
pub fn extension_finder_target(state: Option<&Value>, index: usize, positions: &[Option<[f64; 3]>]) -> Finder {
    let Some(state) = state else { return Finder::Checkpoints };
    match mode_of(state) {
        "race-rumble" => {
            let (roles, teams) = (u32s(state, "roles"), u32s(state, "teams"));
            if roles.get(index) == Some(&RACER) {
                return Finder::Checkpoints;
            }
            let from = positions.get(index).copied().flatten().unwrap_or([0.0; 3]);
            nearest(positions, from, &|i| roles.get(i) == Some(&RACER) && teams.get(i) != teams.get(index)).map_or(Finder::Hidden, Finder::At)
        }
        // Freestyle: no checkpoints to find, the whole track is the arena.
        "freestyle" => Finder::Hidden,
        "hockey" | "soccer" | "tag" | "cops-robbers" => super::party_race::finder_target(state, index, positions),
        "combat" | "deathmatch" => super::combat_race::finder(state, index, positions),
        _ => Finder::Checkpoints,
    }
}

/// The Winner's Circle time an extension gives, or `None` for each truck's own (`extensionResultTime`); `state` is the
/// mode's last state (the JS's `race.extension`).
pub fn extension_result_time(id: &str, length: u32, state: Option<&Value>) -> Option<f64> {
    match id {
        "freestyle" => Some(super::freestyle_race::result_time(length, state)),
        "deathmatch" => super::combat_race::result_time(id, length),
        _ => None,
    }
}

/// `extensionResultTime` with the race's clock, which the ball games give (`race.clock`); the others as
/// `extension_result_time`.
pub fn extension_result_time_at(id: &str, length: u32, state: Option<&Value>, clock: f64) -> Option<f64> {
    super::party_race::result_time(id, length, state, clock).or_else(|| extension_result_time(id, length, state))
}

/// The Winner's Circle's extras for a truck (`extensionResult`'s `{ scoreText?, detail? }`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtensionResult {
    /// The score as shown (Freestyle's one decimal).
    pub score_text: Option<String>,
    /// Lines under the table.
    pub detail: Vec<String>,
}

/// The Winner's Circle's extras for truck `index` from the mode's last state (`extensionResult`).
pub fn extension_result(state: Option<&Value>, index: usize, t: Tr<'_>) -> Option<ExtensionResult> {
    let state = state?;
    match mode_of(state) {
        "freestyle" => super::freestyle_race::result(state, index, t),
        "deathmatch" => super::combat_race::result(state, index, t),
        _ => None,
    }
}

/// Whether truck `index` is out of an extension race (`extensionTruckOut`): a wrecked player watches on (Combat,
/// Deathmatch).
pub fn extension_truck_out(state: Option<&Value>, index: usize) -> bool {
    match state {
        Some(s) if super::combat_race::MODES.contains(&mode_of(s)) => super::combat_race::out(s, index),
        _ => false,
    }
}

/// What the Crash Damage key does in a mode that owns it (`extensionKeyAction`): the mode's action, a message.
pub fn extension_key_action(state: Option<&Value>, index: usize) -> (Option<&'static str>, Option<&'static str>) {
    match state {
        Some(s) if super::combat_race::MODES.contains(&mode_of(s)) => super::combat_race::key_action(Some(s), index),
        _ => (None, None),
    }
}

/// The HUD of a mode whose board has coloured values (Combat, Deathmatch): the board as pieces, the trucks whose dents
/// come out, and the crawl it remembers (`hud`'s `repaired` and `memory.crawl`); `None` for another mode.
pub fn extension_hud_rich(
    state: Option<&Value>, race: &HudRace, names: &[String], t: Tr<'_>, watched: usize, previous: &HudMemory, crawl: bool,
) -> Option<super::combat_race::CombatHud> {
    let state = state?;
    super::combat_race::MODES.contains(&mode_of(state)).then(|| super::combat_race::hud(state, race, names, t, watched, previous, crawl))
}

/// The HUD's rows, messages and sounds for `watched` (`extensionHud`); `None` for no mode state.
pub fn extension_hud(state: Option<&Value>, race: &HudRace, names: &[String], t: Tr<'_>, watched: usize, previous: &HudMemory) -> Option<HudView> {
    let state = state?;
    match mode_of(state) {
        "race-rumble" if state.get("variant").and_then(Value::as_str) == Some(RNR_CHASE) => Some(chase_hud(state, race, names, t, watched, previous)),
        "race-rumble" => Some(rnr_hud(state, race, names, t, watched, previous)),
        "freestyle" => Some(super::freestyle_race::hud(state, race, t, previous)),
        "hockey" | "soccer" | "tag" | "cops-robbers" => super::party_race::hud(state, race, names, t, previous),
        "combat" | "deathmatch" => Some(super::combat_race::hud(state, race, names, t, watched, previous, false).view),
        _ => None,
    }
}

fn name_of(t: Tr<'_>, names: &[String], index: usize) -> String {
    if index == 0 {
        t("You", &[])
    } else {
        names.get(index).cloned().unwrap_or_default()
    }
}

fn left_of(state: &Value) -> Option<f64> {
    state.get("left").and_then(Value::as_f64)
}

fn event_of(state: &Value) -> Option<(String, i64, i64)> {
    let e = state.get("event").filter(|e| e.is_object())?;
    Some((e.get("kind")?.as_str()?.to_string(), e.get("by").and_then(Value::as_f64)? as i64, e.get("racer").and_then(Value::as_f64).unwrap_or(-1.0) as i64))
}

/// The race's board for Race & Rumble's classic and timed block (`RNR.hud`).
fn rnr_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, watched: usize, previous: &HudMemory) -> HudView {
    let (mut flashes, mut sounds) = (Vec::new(), Vec::new());
    let mut phase = previous.phase;
    let variant = rnr_variant(state.get("variant").and_then(Value::as_str));
    let timed = variant == RNR_TIMED;
    let (roles, teams) = (u32s(state, "roles"), u32s(state, "teams"));
    let racer = roles.get(watched) == Some(&RACER);
    let over = state.get("over").and_then(Value::as_bool).unwrap_or(false);
    let left = left_of(state);
    if phase.is_none() {
        if timed {
            let time = left.map(format_race_time).unwrap_or_default();
            flashes.push(if racer { t("You are a Racer: get one of the Racers home within <<1>>.", &[&time]) } else { t("You are a Blocker: hold the Racers off for <<1>>.", &[&time]) });
        } else {
            let team = t(TEAM_NAMES.get(teams.get(watched).copied().unwrap_or(0) as usize).copied().unwrap_or(""), &[]);
            flashes.push(if racer { t("You race for <<1>>: be the first racer home.", &[&team]) } else { t("You block for <<1>>: stop the leading racer and free your own.", &[&team]) });
        }
        phase = Some("started");
    }
    if timed && phase == Some("started") && left.is_some_and(|l| l <= 60.0) && !over {
        flashes.push(t("One minute left!", &[]));
        phase = Some("minute");
    }
    let events = state.get("events").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    if events != previous.events {
        if let Some((kind, by, hit)) = event_of(state).filter(|(_, by, racer)| *by >= 0 && *racer >= 0) {
            sounds.push(HudSound { kind: if kind == "roll" { "yeehaw" } else { "horn" }, truck: by as usize });
            let (a, b) = (name_of(t, names, by as usize), name_of(t, names, hit as usize));
            flashes.push(if kind == "roll" { t("<<1>> rolled <<2>> over!", &[&a, &b]) } else { t("<<1>> blocked <<2>>!", &[&a, &b]) });
        }
    }
    if over && phase != Some("over") {
        if let Some(w) = state.get("winner").and_then(Value::as_f64) {
            let w = w as usize;
            flashes.push(if timed { t("<<1>> win!", &[&t(SIDE_NAMES.get(w).copied().unwrap_or(""), &[])]) } else { t("<<1>> wins!", &[&t(TEAM_NAMES.get(w).copied().unwrap_or(""), &[])]) });
        }
        phase = Some("over");
    }
    let memory = HudMemory { events, phase };
    if race.trucks.is_empty() {
        return HudView { rows: None, flashes, sounds, memory };
    }
    let racers: Vec<usize> = (0..roles.len()).filter(|&i| roles[i] == RACER).collect();
    let lead = racers.iter().copied().find(|&i| race.trucks.get(i).is_some_and(|r| r.place == 1)).or(racers.first().copied());
    let left_row = left.map(|l| vec![t("Time Remaining:", &[]), format_race_time(l)]);
    if timed && !racer {
        let leader = lead.and_then(|i| race.trucks.get(i));
        let mut rows: Vec<Vec<String>> = left_row.into_iter().collect();
        rows.push(vec![t("Racers' lap:", &[]), leader.map_or("-".into(), |l| format!("{}/{}", l.lap.min(race.laps), race.laps))]);
        rows.push(vec![t("Lead racer:", &[]), lead.map_or("-".into(), |i| name_of(t, names, i))]);
        return HudView { rows: Some(rows), flashes, sounds, memory };
    }
    let shown = timing_truck(watched, &teams, &roles, variant);
    let me = race.trucks.get(shown).or(race.trucks.get(watched)).copied().unwrap_or_default();
    let place = if me.place == 0 || roles.get(shown) == Some(&BLOCKER) { "-".to_string() } else { format!("{}/{}", me.place, racers.len()) };
    let mut rows: Vec<Vec<String>> = Vec::new();
    if timed {
        rows.extend(left_row);
    }
    rows.push(vec![t("Lap:", &[]), format_race_time(me.lap_time)]);
    rows.push(vec![t("Best:", &[]), format_race_time(me.best)]);
    if !timed {
        rows.push(vec![t("Clock:", &[]), format_race_time(race.clock)]);
    }
    rows.push(vec![String::new(), String::new()]);
    let (lead_gap, seconds) = race.gap.unwrap_or((false, 0.0));
    rows.push(vec![if lead_gap { t("Lead:", &[]) } else { t("Back:", &[]) }, format_race_time(seconds)]);
    rows.push(vec![t("Place:", &[]), format!("{} {}/{}", t("[lap count]Lap:", &[]), me.lap, race.laps), place]);
    if !racer && shown != watched {
        rows.push(vec![t("Racer:", &[]), name_of(t, names, shown)]);
    }
    HudView { rows: Some(rows), flashes, sounds, memory }
}

/// The chase's board and calls (`chaseHud`).
fn chase_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, watched: usize, previous: &HudMemory) -> HudView {
    let (mut flashes, mut sounds) = (Vec::new(), Vec::new());
    let mut phase = previous.phase;
    let roles = u32s(state, "roles");
    let suspect = roles.iter().position(|&r| r == RACER);
    let is_suspect = suspect == Some(watched);
    let left = left_of(state).unwrap_or(0.0);
    let over = state.get("over").and_then(Value::as_bool).unwrap_or(false);
    if phase.is_none() {
        flashes.push(if is_suspect {
            t("You are the suspect: finish the race within <<1>>.", &[&format_race_time(left)])
        } else {
            t("Bust the suspect, <<1>>: get within <<2>> ft.", &[&suspect.map(|s| name_of(t, names, s)).unwrap_or_default(), &format!("{CHASE_BUST_FT}")])
        });
        phase = Some("started");
    }
    if phase == Some("started") && left > 0.0 && left <= 10.0 && !over {
        flashes.push(t("10 seconds!", &[]));
        phase = Some("ten");
    }
    let events = state.get("events").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    if events != previous.events {
        if let Some((_, by, _)) = event_of(state).filter(|(kind, by, _)| kind == "bust" && *by >= 0) {
            let by = by as usize;
            sounds.push(HudSound { kind: "horn", truck: by });
            let who = name_of(t, names, by);
            flashes.push(if by == watched {
                t("You busted the suspect!", &[])
            } else if is_suspect {
                t("<<1>> busted you!", &[&who])
            } else {
                t("<<1>> busted the suspect!", &[&who])
            });
        }
    }
    if over && phase != Some("over") {
        let row = suspect.and_then(|s| race.trucks.get(s));
        let home = row.is_some_and(|r| r.finished) && state.get("winner").and_then(Value::as_f64) == Some(RACER as f64);
        if is_suspect {
            flashes.push(if home { t("Race complete! <<1>>", &[&format_race_time(row.map_or(0.0, |r| r.race_time))]) } else { t("You did not complete the race in time.", &[]) });
        } else {
            flashes.push(if home { t("The suspect got away!", &[]) } else { t("The cops win!", &[]) });
        }
        phase = Some("over");
    }
    let memory = HudMemory { events, phase };
    if race.trucks.is_empty() {
        return HudView { rows: None, flashes, sounds, memory };
    }
    let time_row = vec![t("Time Remaining:", &[]), format_race_time(left)];
    if !is_suspect {
        let runner = suspect.and_then(|s| race.trucks.get(s));
        let busts = state.get("busts").and_then(|b| b.get(watched)).and_then(Value::as_f64).unwrap_or(0.0);
        let rows = vec![
            time_row,
            vec![t("Suspect:", &[]), suspect.map_or("-".into(), |s| name_of(t, names, s))],
            vec![t("Suspect's lap:", &[]), runner.map_or("-".into(), |r| format!("{}/{}", r.lap.min(race.laps), race.laps))],
            vec![t("Busts:", &[]), format!("{busts}")],
        ];
        return HudView { rows: Some(rows), flashes, sounds, memory };
    }
    let me = race.trucks.get(watched).copied().unwrap_or_default();
    let rows = vec![
        time_row,
        vec![t("Lap:", &[]), format_race_time(me.lap_time)],
        vec![t("Best:", &[]), format_race_time(me.best)],
        vec![t("Place:", &[]), format!("{} {}/{}", t("[lap count]Lap:", &[]), me.lap, race.laps), "-".into()],
    ];
    HudView { rows: Some(rows), flashes, sounds, memory }
}

/// The owner's mode state for the room, truck indexes as vehicle numbers (`extensionNetToWire`); `None` for a mode
/// that cannot be played online.
pub fn extension_net_to_wire(id: &str, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
    match adapter_of(id)? {
        "race-rumble" => Some(rnr_to_wire(state, vehicle_of)),
        id @ ("hockey" | "soccer" | "tag" | "cops-robbers") => super::party_race::to_wire(id, state, vehicle_of),
        id @ ("combat" | "deathmatch") => super::combat_race::to_wire(id, state, vehicle_of),
        _ => None,
    }
}

/// The owner's state back in this machine's truck order (`extensionNetFromWire`).
pub fn extension_net_from_wire(id: &str, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
    if data.is_null() {
        return None;
    }
    match adapter_of(id)? {
        "race-rumble" => Some(rnr_from_wire(data, local_of, count)),
        id @ ("hockey" | "soccer" | "tag" | "cops-robbers") => super::party_race::from_wire(id, data, local_of, count),
        id @ ("combat" | "deathmatch") => super::combat_race::from_wire(id, data, local_of),
        _ => None,
    }
}

/// A mode that judges each truck where it is driven (Combat): the state each machine sends of its trucks, and back
/// (`extensionNetOwnToWire`, `extensionNetOwnFromWire`): Combat's and Deathmatch's.
pub fn extension_net_own_to_wire(id: &str, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
    if state.is_null() {
        return None;
    }
    super::combat_race::own_to_wire(adapter_of(id)?, state, vehicle_of)
}
pub fn extension_net_own_from_wire(id: &str, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
    if data.is_null() {
        return None;
    }
    super::combat_race::own_from_wire(adapter_of(id)?, data, local_of, count)
}

/// An extension mode's teams (Hockey, Soccer, Race & Rumble) by truck, for the team chat (race.js `teamOf`).
pub fn extension_team_of(state: Option<&Value>, index: usize) -> Option<u32> {
    let v = state?.get("teams")?.as_array()?.get(index)?.as_f64()?;
    (v >= 0.0 && v.fract() == 0.0).then_some(v as u32)
}

// The rules the race screen needs besides the adapter.
pub use rnr::RaceRow;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::race_rumble::{COP_COLOUR, ROBBER_COLOUR};

    fn tr(tag: &str, args: &[&str]) -> String {
        crate::strings::fill(tag, args)
    }

    // tests/party-modes.test.mjs "Race & Rumble's labels say who races and who blocks; the race takes the dialog's picks"
    #[test]
    fn labels_say_who_races_and_who_blocks() {
        let names: Vec<String> = ["You", "Mark", "Greg", "Rich"].iter().map(|s| s.to_string()).collect();
        let e = extension_by_id("race-rumble");
        let mut s = Map::new();
        s.insert("variant".into(), json!("classic"));
        let picks = [Some(TeamPick { team: Some(0), role: Some(BLOCKER) }), None, None, None];
        let race = prepare_extension_race(e, &PrepareCtx { entrants: 4, length: 3, settings: &s, picks: Some(&picks) }).unwrap();
        assert_eq!(race.simulation["roles"][0], json!(BLOCKER));
        assert_eq!(race.simulation["variant"], json!("classic"));
        let labels = extension_truck_labels(Some(&race.dress), &names, &|i| Some(vec![names[i].clone()]));
        assert_eq!(labels[0], Some(vec!["You".to_string(), "Blocker".to_string()]));
        let mut second: Vec<String> = labels.iter().map(|l| l.as_ref().unwrap()[1].clone()).collect();
        second.sort();
        assert_eq!(second, ["Blocker", "Blocker", "Racer", "Racer"]);
        let mut s = Map::new();
        s.insert("variant".into(), json!("timed"));
        s.insert("minutes".into(), json!(4));
        let timed = prepare_extension_race(e, &PrepareCtx { entrants: 4, length: 3, settings: &s, picks: None }).unwrap();
        assert_eq!(timed.simulation["minutes"], json!(4));
        assert_eq!(timed.simulation["teams"], timed.simulation["roles"]);
    }

    // tests/party-modes.test.mjs "the race adapter: finder targets, map marks and the network state" (its Race & Rumble
    // line: a racer keeps the checkpoints)
    #[test]
    fn a_racer_keeps_the_checkpoints() {
        let positions = [Some([0.0, 0.0, 0.0]), Some([100.0, 0.0, 0.0]), Some([300.0, 0.0, 0.0])];
        let rnr = json!({ "mode": "race-rumble", "teams": [0, 0, 1, 1], "roles": [RACER, BLOCKER, RACER, BLOCKER] });
        assert_eq!(extension_finder_target(Some(&rnr), 0, &positions), Finder::Checkpoints);
        assert_eq!(extension_finder_target(Some(&rnr), 1, &positions), Finder::At([300.0, 0.0, 0.0]));
        assert_eq!(extension_finder_target(None, 1, &positions), Finder::Checkpoints);
    }

    // tests/party-modes.test.mjs "Chase's labels, colours and arrow: the suspect red with the arrow, the cops blue and
    // pointed at it"
    #[test]
    fn chase_labels_colours_and_arrow() {
        let names: Vec<String> = ["You", "Mark", "Greg"].iter().map(|s| s.to_string()).collect();
        let mut s = Map::new();
        s.insert("variant".into(), json!("chase"));
        s.insert("minutes".into(), json!(5));
        let race = prepare_extension_race(extension_by_id("race-rumble"), &PrepareCtx { entrants: 3, length: 2, settings: &s, picks: None }).unwrap();
        assert_eq!(race.dress["marker"], json!(ROBBER_COLOUR));
        let labels = extension_truck_labels(Some(&race.dress), &names, &|i| Some(vec![names[i].clone()]));
        assert_eq!(labels.iter().map(|l| l.as_ref().unwrap()[1].as_str()).collect::<Vec<_>>(), ["Suspect", "Cop", "Cop"]);
        assert_eq!(extension_marker_target(Some(&race.dress)), 0);
        assert!(extension_map_marks(Some(&race.dress), 3)[0].as_ref().unwrap().arrow);
        assert_eq!(extension_truck_marks(Some(&race.dress), 3)[1].as_deref(), Some(COP_COLOUR));
        let p = [Some([0.0, 0.0, 0.0]), Some([9.0, 0.0, 9.0]), Some([5.0, 0.0, 5.0])];
        assert_eq!(extension_finder_target(Some(&race.dress), 1, &p), Finder::At([0.0, 0.0, 0.0]));
        assert_eq!(extension_finder_target(Some(&race.dress), 0, &p), Finder::Checkpoints);
        assert_eq!(extension_marker_target(Some(&json!({ "mode": "race-rumble", "variant": "timed", "roles": [RACER, BLOCKER] }))), -1);
        let state = json!({ "teams": [0, 1, 1], "roles": [0, 1, 1], "variant": "chase", "events": 2, "busts": [0, 1, 1], "coolUntil": 7 });
        let wire = extension_net_from_wire("race-rumble", &extension_net_to_wire("race-rumble", &state, &|i| i as u32 + 1).unwrap(), &|v| v.checked_sub(1).map(|i| i as usize), 3).unwrap();
        assert_eq!((wire["busts"].clone(), wire["coolUntil"].clone(), wire["variant"].clone()), (json!([0, 1, 1]), json!(7.0), json!("chase")));
    }

    #[test]
    fn the_board_a_classic_blocker_sees_is_its_racer_s() {
        let names: Vec<String> = ["You", "Mark"].iter().map(|s| s.to_string()).collect();
        let state = json!({ "mode": "race-rumble", "variant": "classic", "teams": [0, 0], "roles": [BLOCKER, RACER], "events": 0, "over": false, "left": null });
        let race = HudRace { laps: 3, clock: 10.0, gap: Some((true, 1.5)), trucks: vec![HudRaceTruck::default(), HudRaceTruck { place: 1, lap: 2, lap_time: 5.0, best: 30.0, ..Default::default() }], ..Default::default() };
        let v = extension_hud(Some(&state), &race, &names, &tr, 0, &HudMemory::default()).unwrap();
        assert_eq!(v.flashes, ["You block for Red: stop the leading racer and free your own."]);
        let rows = v.rows.unwrap();
        assert_eq!(rows.last().unwrap(), &vec!["Racer:".to_string(), "Mark".to_string()]);
        assert_eq!(rows[rows.len() - 2][2], "1/1");
        // The next frame says nothing new.
        let again = extension_hud(Some(&state), &race, &names, &tr, 0, &v.memory).unwrap();
        assert!(again.flashes.is_empty());
    }
}
