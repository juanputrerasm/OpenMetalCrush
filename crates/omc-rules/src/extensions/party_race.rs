//! Hockey's, Soccer's, Tag's and Cops & Robbers' entries of the race adapter, ported from OpenMTM2
//! `src/game/extensions/race-loader.js` (`BALL_GAME`, `HOCKEY`, `SOCCER`, `TAG`, `tag64Hud`, `CNR`): the race data
//! (the rink or pitch read from the track, the teams, the start spots, the boards as walls), the names over the trucks
//! and their colours, the map's marks and the ball on it, the arrow's truck, the finder, the Winner's Circle time, the
//! HUD's board and messages, and the state over the network. Kept apart from `race_loader` as `freestyle_race` is;
//! `race_loader` calls these.

use super::cops_robbers::{cnr_from_wire, cnr_to_wire, COP_COLOUR, COP_NAME, ROBBER_COLOUR, ROBBER_NAME};
use super::hockey::{hockey_from_wire, hockey_rink, hockey_spot, hockey_teams, hockey_to_wire, Board, RinkBox, Spot};
use super::race_loader::{ExtensionRace, Finder, HudMemory, HudRace, HudView, MapMark, PrepareCtx, Tr};
use super::soccer::soccer_pitch;
use super::tag::{tag_from_wire, tag_scoring_of, tag_to_wire, IT_COLOUR, TAG64_ROUND_S, TAG_MTM64};
use super::teams::{picked_teams, TEAM_COLOURS, TEAM_NAMES};
use super::Manifest;
use crate::race_setup::format_race_time;
use serde_json::{json, Value};

/// The modes with an entry here.
pub const MODES: [&str; 4] = ["hockey", "soccer", "tag", "cops-robbers"];

/// What a mode reads of the track as it prepares (`ctx.build`, `ctx.groundHeightAt`): the boxes the rink or pitch is
/// read from (`rinkBoxes(build)` for Hockey, `pitchBoxes(build)` for Soccer), the terrain's height and the water level.
pub struct TrackCtx<'a> {
    pub boxes: &'a [RinkBox],
    pub ground_at: &'a dyn Fn(f64, f64) -> f64,
    pub water_level_ft: Option<f64>,
}

/// What a mode changes of the race besides its payload: no course (Hockey and Soccer: `course: []`, and so no route
/// courses), walls added to the track's (Hockey's boards), and each truck's start (`start(index, fallback)`; none
/// keeps the grid's).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RaceLayout {
    pub no_course: bool,
    pub walls: Vec<Board>,
    pub starts: Option<Vec<Spot>>,
}

fn picked_teams_of(ctx: &PrepareCtx<'_>) -> Vec<Option<u32>> {
    (0..ctx.entrants).map(|i| ctx.picks.and_then(|p| p.get(i).copied().flatten()).and_then(|p| p.team)).collect()
}

fn num_setting(ctx: &PrepareCtx<'_>, key: &str) -> Value {
    ctx.settings.get(key).cloned().unwrap_or(Value::from(0))
}

/// `HOCKEY.prepare`, `SOCCER.prepare`, `TAG.prepare` and `CNR.prepare`. A track with no rink or pitch is refused with
/// the JS's message (it throws).
pub fn prepare(e: &Manifest, ctx: &PrepareCtx<'_>, track: Option<&TrackCtx<'_>>, random: &mut dyn FnMut() -> f64) -> Result<(ExtensionRace, RaceLayout), String> {
    match e.id {
        "hockey" | "soccer" => {
            let hockey = e.id == "hockey";
            let rink = track.and_then(|t| if hockey { hockey_rink(t.boxes, t.ground_at, t.water_level_ft) } else { soccer_pitch(t.boxes, t.ground_at) });
            let Some(rink) = rink else {
                return Err(if hockey {
                    "This track has no hockey rink: Hockey needs Breakneck Ridge's frozen lake, its puck and its two goals.".into()
                } else {
                    "This track has no soccer pitch: Soccer needs Highlands Rally's ball and its four goal posts.".into()
                });
            };
            // Hockey without the dialog's picks splits the teams at random; Soccer always goes by the picks.
            let teams = if hockey && ctx.picks.is_none() { hockey_teams(ctx.entrants, random) } else { picked_teams(ctx.entrants, &picked_teams_of(ctx), 2, random) };
            let r = rink.to_value();
            let simulation = json!({
                "mode": e.id, "rink": r, "teams": teams, "goals": ctx.length, "minutes": num_setting(ctx, "minutes"),
                "suddenDeath": ctx.settings.get("suddenDeath") != Some(&Value::Bool(false)),
            });
            let layout = RaceLayout {
                no_course: true,
                walls: if hockey { rink.boards.clone() } else { Vec::new() },
                starts: Some((0..ctx.entrants).map(|i| hockey_spot(&rink, &teams, i)).collect()),
            };
            Ok((ExtensionRace { id: e.id, dress: json!({ "mode": e.id, "rink": r, "teams": teams }), simulation }, layout))
        }
        "tag" => {
            let scoring = tag_scoring_of(ctx.settings);
            // MTM64's rules play a fixed 5 minute round.
            let minutes = if scoring.rules == TAG_MTM64 { json!(TAG64_ROUND_S / 60.0) } else { json!(ctx.length) };
            let simulation = json!({ "mode": e.id, "minutes": minutes, "scoring": scoring.to_value() });
            Ok((ExtensionRace { id: e.id, dress: json!({ "mode": e.id, "marker": IT_COLOUR }), simulation }, RaceLayout::default()))
        }
        "cops-robbers" => {
            let simulation = json!({ "mode": e.id, "minutes": ctx.length });
            Ok((ExtensionRace { id: e.id, dress: json!({ "mode": e.id, "marker": ROBBER_COLOUR }), simulation }, RaceLayout::default()))
        }
        _ => Err(format!("{} has no entry here", e.id)),
    }
}

fn mode_of(state: &Value) -> &str {
    state.get("mode").and_then(Value::as_str).unwrap_or("")
}

fn int(state: &Value, key: &str) -> i64 {
    state.get(key).and_then(Value::as_f64).map_or(-1, |x| x as i64)
}

fn teams(state: &Value) -> Vec<u32> {
    state.get("teams").and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as u32).collect()).unwrap_or_default()
}

fn team_colour(t: Option<&u32>) -> String {
    TEAM_COLOURS[t.copied().unwrap_or(0) as usize % TEAM_COLOURS.len()].to_string()
}

/// The names over the trucks (`labels`): the ball games add each truck's team under its label; Cops & Robbers its
/// role. Tag keeps the race's own.
pub fn labels(state: &Value, names: &[String], base: &dyn Fn(usize) -> Option<Vec<String>>) -> Vec<Option<Vec<String>>> {
    match mode_of(state) {
        "hockey" | "soccer" => {
            let teams = teams(state);
            (0..names.len())
                .map(|i| match base(i) {
                    Some(mut lines) => {
                        lines.push(TEAM_NAMES.get(teams.get(i).copied().unwrap_or(0) as usize).copied().unwrap_or("").to_string());
                        Some(lines)
                    }
                    None => Some(vec![names[i].clone()]),
                })
                .collect()
        }
        // OpenMTM2's `${label}\n${role}` makes one line of the label and the role, a two-line label joined by a comma
        // (docs/OPENMTM2_BUGS.md, "Cops & Robbers' labels are one line").
        "cops-robbers" => {
            let robber = int(state, "robber");
            (0..names.len())
                .map(|i| {
                    let role = if i as i64 == robber { ROBBER_NAME } else { COP_NAME };
                    Some(vec![match base(i) {
                        Some(lines) => format!("{}\n{role}", lines.join(",")),
                        None => names[i].clone(),
                    }])
                })
                .collect()
        }
        _ => (0..names.len()).map(base).collect(),
    }
}

/// The labels' colours (`marks`): the ball games by team, Cops & Robbers by role; Tag none.
pub fn marks(state: &Value, count: usize) -> Vec<Option<String>> {
    match mode_of(state) {
        "hockey" | "soccer" => {
            let teams = teams(state);
            (0..count).map(|i| Some(team_colour(teams.get(i)))).collect()
        }
        "cops-robbers" => {
            let robber = int(state, "robber");
            (0..count).map(|i| Some(if i as i64 == robber { ROBBER_COLOUR } else { COP_COLOUR }.to_string())).collect()
        }
        _ => vec![None; count],
    }
}

/// Each truck's colour and marker on the map (`mapMarks`): the ball games by team, It with the arrow, the robber with
/// the arrow and the cops in blue.
pub fn map_marks(state: &Value, count: usize) -> Vec<Option<MapMark>> {
    match mode_of(state) {
        "hockey" | "soccer" => marks(state, count).into_iter().map(|c| c.map(|color| MapMark { color, arrow: false })).collect(),
        "tag" => {
            let it = int(state, "it");
            (0..count).map(|i| (i as i64 == it).then(|| MapMark { color: IT_COLOUR.into(), arrow: true })).collect()
        }
        "cops-robbers" => {
            let robber = int(state, "robber");
            (0..count).map(|i| Some(if i as i64 == robber { MapMark { color: ROBBER_COLOUR.into(), arrow: true } } else { MapMark { color: COP_COLOUR.into(), arrow: false } })).collect()
        }
        _ => vec![None; count],
    }
}

fn ball(state: &Value) -> Option<[f64; 3]> {
    let b = state.get("ball")?.as_array()?;
    Some([b.first()?.as_f64()?, b.get(1)?.as_f64()?, b.get(2)?.as_f64()?])
}

/// Other things on the map (`mapPoints`): the ball games' ball, in white.
pub fn map_points(state: &Value) -> Vec<([f64; 3], String)> {
    match (mode_of(state), ball(state)) {
        ("hockey" | "soccer", Some(b)) => vec![(b, "#ffffff".into())],
        _ => Vec::new(),
    }
}

/// The truck the arrow hangs over (`markerTarget`): It, the robber; none in the ball games.
pub fn marker_target(state: &Value) -> i64 {
    match mode_of(state) {
        "tag" => int(state, "it"),
        "cops-robbers" => int(state, "robber"),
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

/// Where truck `index`'s finder points (`finderTarget`): every truck at the ball; It at the nearest truck it may tag,
/// the others at It; the cops at the robber, the robber at the nearest cop.
pub fn finder_target(state: &Value, index: usize, positions: &[Option<[f64; 3]>]) -> Finder {
    let from = positions.get(index).copied().flatten().unwrap_or([0.0; 3]);
    let found = |p: Option<[f64; 3]>| p.map_or(Finder::Hidden, Finder::At);
    match mode_of(state) {
        "hockey" | "soccer" => found(ball(state)),
        "tag" => {
            let (it, safe) = (int(state, "it"), int(state, "safe"));
            if index as i64 == it {
                found(nearest(positions, from, &|i| i != index && i as i64 != safe))
            } else {
                found(usize::try_from(it).ok().and_then(|i| positions.get(i).copied().flatten()))
            }
        }
        "cops-robbers" => {
            let robber = int(state, "robber");
            if index as i64 == robber {
                found(nearest(positions, from, &|i| i != index))
            } else {
                found(usize::try_from(robber).ok().and_then(|i| positions.get(i).copied().flatten()))
            }
        }
        _ => Finder::Checkpoints,
    }
}

/// The Winner's Circle time (`resultTime`): the ball games the race's clock, Tag its round (MTM64's 5 minutes), Cops &
/// Robbers its minutes.
pub fn result_time(id: &str, length: u32, state: Option<&Value>, clock: f64) -> Option<f64> {
    match id {
        "hockey" | "soccer" => Some(clock),
        "tag" => Some(if state.and_then(|s| s.get("rules")).and_then(Value::as_str) == Some(TAG_MTM64) { TAG64_ROUND_S } else { length as f64 * 60.0 }),
        "cops-robbers" => Some(length as f64 * 60.0),
        _ => None,
    }
}

fn name_of(t: Tr<'_>, names: &[String], index: i64) -> String {
    if index == 0 {
        t("You", &[])
    } else {
        usize::try_from(index).ok().and_then(|i| names.get(i)).cloned().unwrap_or_default()
    }
}

fn f(state: &Value, key: &str) -> f64 {
    state.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// `summitBoard(race.trucks, names)`: every driver with their score, the leader first.
fn summit_board(race: &HudRace, names: &[String]) -> Vec<Vec<String>> {
    let mut rows: Vec<(String, f64, usize)> =
        race.trucks.iter().enumerate().map(|(i, r)| (names.get(i).cloned().unwrap_or_else(|| format!("Driver {}", i + 1)), (r.score + 0.5).floor(), i)).collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    rows.into_iter().enumerate().filter(|(k, _)| crate::race_setup::on_board(*k, None)).map(|(_, (name, score, _))| vec![name, format!("{score}")]).collect()
}

fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// The HUD of a mode here (`hud`).
pub fn hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, previous: &HudMemory) -> Option<HudView> {
    Some(match mode_of(state) {
        "hockey" => ball_game_hud(state, race, names, t, previous, "Puck out of the rink. Face-off!"),
        "soccer" => ball_game_hud(state, race, names, t, previous, "Ball out of play. Kick-off!"),
        "tag" if state.get("rules").and_then(Value::as_str) == Some(TAG_MTM64) => tag64_hud(state, race, names, t, previous),
        "tag" => tag_hud(state, race, names, t, previous),
        "cops-robbers" => cnr_hud(state, race, names, t, previous),
        _ => return None,
    })
}

fn place_row(t: Tr<'_>, race: &HudRace) -> Vec<String> {
    vec![t("Place:", &[]), format!("{}/{}", race.trucks.first().map_or(0, |r| r.place), race.trucks.len())]
}

/// `ballGameHud(outMessage)`.
fn ball_game_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, previous: &HudMemory, out_message: &str) -> HudView {
    let mut flashes = Vec::new();
    let mut phase = previous.phase;
    let teams = teams(state);
    let mine = teams.first().copied().unwrap_or(0) as usize;
    let score = |k: usize| state.get("score").and_then(|s| s.get(k)).and_then(Value::as_f64).unwrap_or(0.0);
    let (s0, s1) = (format!("{}", score(0)), format!("{}", score(1)));
    let sudden = state.get("suddenDeath").and_then(Value::as_bool).unwrap_or(false);
    let clock = if sudden {
        vec![t("Clock:", &[]), t("Sudden death", &[])]
    } else if let Some(left) = state.get("left").and_then(Value::as_f64) {
        vec![t("Time Remaining:", &[]), format_race_time(left)]
    } else {
        vec![t("Clock:", &[]), format_race_time(race.clock)]
    };
    let team_name = |k: usize| t(TEAM_NAMES.get(k).copied().unwrap_or(""), &[]);
    let rows = vec![
        vec![format!("{}:", team_name(0)), s0.clone()],
        vec![format!("{}:", team_name(1)), s1.clone()],
        clock,
        vec![String::new(), String::new()],
        vec![t("Team:", &[]), team_name(mine)],
        vec![t("Goals:", &[]), format!("{}", race.trucks.first().map_or(0.0, |r| r.score))],
    ];
    let events = f(state, "events") as i64;
    if events != previous.events {
        let e = state.get("event").filter(|e| e.is_object());
        match e.and_then(|e| e.get("kind")).and_then(Value::as_str) {
            Some("goal") => {
                let e = e.unwrap();
                let (scorer, own) = (int(e, "scorer"), int(e, "own"));
                let by = if scorer >= 0 {
                    format!(" ({})", name_of(t, names, scorer))
                } else if own >= 0 {
                    format!(" ({})", t("own goal, <<1>>", &[&name_of(t, names, own)]))
                } else {
                    String::new()
                };
                flashes.push(format!("{}{by}  {s0} - {s1}", t("<<1>> scores!", &[&team_name(f(e, "team") as usize)])));
            }
            Some("out") => flashes.push(t(out_message, &[])),
            Some("sudden") => flashes.push(t("Time! Tied <<1>> - <<2>>: sudden death, the next goal wins.", &[&s0, &s1])),
            _ => {}
        }
    }
    let now = state.get("phase").and_then(Value::as_str).unwrap_or("play");
    if now == "faceoff" && phase != Some("faceoff") && events > 0 {
        flashes.push(if sudden { t("Face-off! Sudden death: the next goal wins", &[]) } else { t("Face-off! First to <<1>>", &[&format!("{}", f(state, "target"))]) });
    } else if now == "over" && phase != Some("over") {
        let winner = match state.get("winner").and_then(Value::as_f64) {
            Some(w) => w as i64,
            None if score(0) == score(1) => -1,
            None if score(0) > score(1) => 0,
            None => 1,
        };
        flashes.push(if winner < 0 { t("Time! A draw, <<1>> - <<2>>.", &[&s0, &s1]) } else { t("<<1>> wins!", &[&team_name(winner as usize)]) });
    }
    phase = Some(match now {
        "goal" => "goal",
        "faceoff" => "faceoff",
        "over" => "over",
        _ => "play",
    });
    HudView { rows: Some(rows), flashes, sounds: Vec::new(), memory: HudMemory { events, phase } }
}

fn points_of(state: &Value, i: usize) -> f64 {
    state.get("points").and_then(|p| p.get(i)).and_then(Value::as_f64).unwrap_or(0.0)
}

/// `TAG.hud` under OpenMTM2's rules.
fn tag_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, previous: &HudMemory) -> HudView {
    let mut flashes = Vec::new();
    let mut phase = previous.phase;
    let it = int(state, "it");
    let rate = state.get("rates").and_then(|r| r.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
    let zone = if it == 0 || state.get("proximity") == Some(&Value::Bool(false)) {
        "-".to_string()
    } else if rate > 0.0 {
        t("+<<1>> a second", &[&format!("{rate}")])
    } else {
        t("too far from It", &[])
    };
    let it_time = state.get("itTime").and_then(|r| r.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
    let mut rows = vec![
        vec![t("Time Remaining:", &[]), format_race_time(f(state, "left"))],
        vec![t("Points:", &[]), format!("{}", js_round(points_of(state, 0)))],
        vec![t("It:", &[]), if it == 0 { t("You", &[]) } else { usize::try_from(it).ok().and_then(|i| names.get(i)).cloned().unwrap_or_default() }],
        vec![t("Scoring:", &[]), zone],
        vec![t("It time:", &[]), format_race_time(it_time)],
        place_row(t, race),
        vec![String::new(), String::new()],
    ];
    rows.extend(summit_board(race, names));
    let events = f(state, "events") as i64;
    if events != previous.events {
        if let Some(e) = state.get("event").filter(|e| e.is_object()) {
            let (from, to) = (int(e, "from"), int(e, "to"));
            let points = f(e, "points");
            let p = if points != 0.0 { format!("{points}") } else { String::new() };
            if to == 0 {
                flashes.push(format!("{}{}", t("<<1>> tagged you. You're It!", &[&name_of(t, names, from)]), if p.is_empty() { String::new() } else { format!(" (-{p})") }));
            } else if from == 0 {
                flashes.push(format!("{}{}", t("You tagged <<1>>!", &[&name_of(t, names, to)]), if p.is_empty() { String::new() } else { format!(" (+{p})") }));
            } else {
                flashes.push(format!("{}{}", t("<<1>> tagged <<2>>!", &[&name_of(t, names, from), &name_of(t, names, to)]), if p.is_empty() { String::new() } else { format!(" (+{p})") }));
            }
        }
    }
    if phase.is_none() && race.started {
        flashes.push(if it == 0 { t("You're It! Wait for it...", &[]) } else { t("<<1>> is It! Stay close to score.", &[&name_of(t, names, it)]) });
        phase = Some("started");
    }
    HudView { rows: Some(rows), flashes, sounds: Vec::new(), memory: HudMemory { events, phase } }
}

/// `tag64Hud`: whole points, the rate now, and the passes and out-of-bounds penalties.
fn tag64_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, previous: &HudMemory) -> HudView {
    let mut flashes = Vec::new();
    let mut phase = previous.phase;
    let it = int(state, "it");
    let rate = state.get("rates").and_then(|r| r.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
    let it_time = state.get("itTime").and_then(|r| r.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
    let mut rows = vec![
        vec![t("Time Remaining:", &[]), format_race_time(f(state, "left"))],
        vec![t("Points:", &[]), t("<<1>> points", &[&format!("{}", points_of(state, 0).floor())])],
        vec![t("It:", &[]), if it == 0 { t("You", &[]) } else { usize::try_from(it).ok().and_then(|i| names.get(i)).cloned().unwrap_or_default() }],
        vec![t("Scoring:", &[]), if it == 0 { "-".to_string() } else { t("+<<1>> a second", &[&format!("{}", js_round(rate * 10.0) / 10.0)]) }],
        vec![t("It time:", &[]), format_race_time(it_time)],
        place_row(t, race),
        vec![String::new(), String::new()],
    ];
    rows.extend(summit_board(race, names));
    let events = f(state, "events") as i64;
    if events != previous.events {
        if let Some(e) = state.get("event").filter(|e| e.is_object()) {
            let (from, to) = (int(e, "from"), int(e, "to"));
            if e.get("kind").and_then(Value::as_str) == Some("out") {
                flashes.push(if to == 0 { t("Out of bounds: you're It!", &[]) } else { t("<<1>> went out of bounds and is It!", &[&name_of(t, names, to)]) });
            } else if from == 0 {
                flashes.push(t("You passed It to <<1>>! +<<2>>", &[&name_of(t, names, to), &format!("{}", f(e, "points"))]));
            } else if to == 0 {
                flashes.push(t("<<1>> passed It to you!", &[&name_of(t, names, from)]));
            } else {
                flashes.push(t("<<1>> passed It to <<2>>!", &[&name_of(t, names, from), &name_of(t, names, to)]));
            }
        }
    }
    if phase.is_none() && race.started {
        flashes.push(if it == 0 { t("You're It! Get within 25 ft of a truck to pass it on.", &[]) } else { t("<<1>> is It! Stay close, but not within 25 ft.", &[&name_of(t, names, it)]) });
        phase = Some("started");
    }
    HudView { rows: Some(rows), flashes, sounds: Vec::new(), memory: HudMemory { events, phase } }
}

/// `CNR.hud`.
fn cnr_hud(state: &Value, race: &HudRace, names: &[String], t: Tr<'_>, previous: &HudMemory) -> HudView {
    let mut flashes = Vec::new();
    let mut phase = previous.phase;
    let robber_i = int(state, "robber");
    let robber = robber_i == 0;
    let safe = f(state, "safe");
    let captures = state.get("captures").and_then(|c| c.get(0)).and_then(Value::as_f64).unwrap_or(0.0);
    let mut rows = vec![
        vec![t("Time Remaining:", &[]), format_race_time(f(state, "left"))],
        vec![t("Points:", &[]), format!("{}", js_round(points_of(state, 0)))],
        vec![t("Robber:", &[]), if robber { t("You", &[]) } else { name_of(t, names, robber_i) }],
        if robber { vec![t("Safe for:", &[]), if safe > 0.0 { format_race_time(safe) } else { "-".into() }] } else { vec![t("Captures:", &[]), format!("{captures}")] },
        place_row(t, race),
        vec![String::new(), String::new()],
    ];
    rows.extend(summit_board(race, names));
    let events = f(state, "events") as i64;
    let event = state.get("event").filter(|e| e.get("kind").and_then(Value::as_str) == Some("capture"));
    if let (true, Some(e)) = (events != previous.events, event) {
        let by = int(e, "by");
        flashes.push(if robber {
            t("<<1>> captured you! The helicopter takes you away.", &[&name_of(t, names, by)])
        } else if by == 0 {
            t("You captured the robber!", &[])
        } else {
            t("<<1>> captured <<2>>!", &[&name_of(t, names, by), &name_of(t, names, robber_i)])
        });
    }
    if phase.is_none() && race.started {
        flashes.push(if robber { t("You're the robber! Get away!", &[]) } else { t("<<1>> is the robber. Turn it over, then touch it!", &[&name_of(t, names, robber_i)]) });
        phase = Some("started");
    }
    HudView { rows: Some(rows), flashes, sounds: Vec::new(), memory: HudMemory { events, phase } }
}

/// The owner's state for the room (`toWire`).
pub fn to_wire(id: &str, state: &Value, vehicle_of: &dyn Fn(usize) -> u32) -> Option<Value> {
    match id {
        "hockey" | "soccer" => Some(hockey_to_wire(state, vehicle_of)),
        "tag" => Some(tag_to_wire(state, vehicle_of)),
        "cops-robbers" => Some(cnr_to_wire(state, vehicle_of)),
        _ => None,
    }
}

/// The owner's state in this machine's truck order (`fromWire`).
pub fn from_wire(id: &str, data: &Value, local_of: &dyn Fn(u32) -> Option<usize>, count: usize) -> Option<Value> {
    match id {
        "hockey" | "soccer" => Some(hockey_from_wire(data, local_of, count)),
        "tag" => Some(tag_from_wire(data, local_of, count)),
        "cops-robbers" => Some(cnr_from_wire(data, local_of, count)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::extension_by_id;
    use super::super::race_loader::{extension_finder_target, extension_map_marks, extension_net_from_wire, extension_net_to_wire, prepare_extension_race};
    use super::*;
    use serde_json::Map;

    fn tr(tag: &str, args: &[&str]) -> String {
        crate::strings::fill(tag, args)
    }

    // tests/party-modes.test.mjs "the race adapter: finder targets, map marks and the network state"
    #[test]
    fn finder_targets_map_marks_and_the_network_state() {
        let positions = [Some([0.0, 0.0, 0.0]), Some([100.0, 0.0, 0.0]), Some([300.0, 0.0, 0.0])];
        let tag = json!({ "mode": "tag", "it": 1, "safe": -1 });
        assert_eq!(extension_finder_target(Some(&tag), 0, &positions), Finder::At([100.0, 0.0, 0.0]), "a free truck's finder points at It");
        assert_eq!(extension_finder_target(Some(&tag), 1, &positions), Finder::At([0.0, 0.0, 0.0]), "It's finder at the nearest truck");
        assert!(extension_map_marks(Some(&tag), 3)[1].as_ref().unwrap().arrow);
        assert_eq!(extension_finder_target(Some(&json!({ "mode": "soccer", "ball": [5, 6, 7] })), 0, &positions), Finder::At([5.0, 6.0, 7.0]));
        let cnr = json!({ "robber": 2, "points": [60, 0, 9], "captures": [1, 0, 0], "safeUntil": 12, "events": 1, "resets": 1, "spot": { "pos": [1, 2, 3], "heading": 0 }, "event": { "kind": "capture", "by": 0 }, "over": false });
        let back = extension_net_from_wire("cops-robbers", &extension_net_to_wire("cops-robbers", &cnr, &|i| i as u32 + 1).unwrap(), &|v| v.checked_sub(1).map(|i| i as usize), 3).unwrap();
        assert_eq!(back["robber"], json!(2));
        assert_eq!(back["points"], json!([60, 0, 9]));
        assert_eq!(back["spot"]["pos"], json!([1, 2, 3]));
    }

    // tests/party-modes.test.mjs "Tag with MTM64's rules plays a 5 minute round whatever the length set"
    #[test]
    fn mtm64_tag_plays_a_five_minute_round() {
        let mut s = Map::new();
        s.insert("rules".into(), json!("mtm64"));
        let ctx = PrepareCtx { entrants: 2, length: 12, settings: &s, picks: None };
        assert_eq!(prepare_extension_race(extension_by_id("tag"), &ctx).unwrap().simulation["minutes"], json!(5.0));
        let empty = Map::new();
        let ctx = PrepareCtx { entrants: 2, length: 12, settings: &empty, picks: None };
        assert_eq!(prepare_extension_race(extension_by_id("tag"), &ctx).unwrap().simulation["minutes"], json!(12));
    }

    // tests/net-extension.test.mjs "Soccer's teams, goals and ball reach another machine in its order, as Hockey's"
    #[test]
    fn soccer_state_reaches_another_machine_as_hockey_s() {
        let (owner, follower) = ([3u32, 1, 2], [1u32, 2, 3]);
        let state = json!({
            "teams": [1, 0, 0], "goals": [0, 3, 1], "score": [0, 0], "phase": "play", "timer": 0, "lastTouch": -1, "events": 0,
            "event": { "kind": "goal", "team": 1, "scorer": 1, "own": 2 }, "resets": 1, "over": false,
            "puck": { "pos": [4, 5, 6], "vel": [1, 0, 0], "bvel": [0, 0, 0], "rates": [0, 0, 0], "euler": [0, 0, 0] },
        });
        let wire: Value = serde_json::from_str(&extension_net_to_wire("soccer", &state, &|i| owner[i]).unwrap().to_string()).unwrap();
        let got = extension_net_from_wire("soccer", &wire, &|v| follower.iter().position(|&x| x == v), 3).unwrap();
        let at = |v: u32| follower.iter().position(|&x| x == v).unwrap();
        assert_eq!(got["teams"], json!([0, 0, 1]));
        assert_eq!(got["goals"], json!([3, 1, 0]));
        assert_eq!(got["event"]["scorer"], json!(at(1)));
        assert_eq!(got["event"]["own"], json!(at(2)));
        assert_eq!(got["puck"]["pos"], json!([4, 5, 6]));
    }

    #[test]
    fn hockey_needs_its_rink() {
        let s = Map::new();
        let ctx = PrepareCtx { entrants: 2, length: 3, settings: &s, picks: None };
        assert!(prepare_extension_race(extension_by_id("hockey"), &ctx).is_none());
        let boxes = super::super::hockey::tests::boxes();
        let track = TrackCtx { boxes: &boxes, ground_at: &super::super::hockey::tests::lake, water_level_ft: Some(super::super::hockey::tests::ICE) };
        let (race, layout) = prepare(extension_by_id("hockey").unwrap(), &ctx, Some(&track), &mut || 0.2).unwrap();
        assert_eq!(race.simulation["teams"], json!([0, 1]));
        assert_eq!(race.simulation["goals"], json!(3));
        assert_eq!(race.simulation["suddenDeath"], json!(true));
        assert!(layout.no_course && layout.walls.len() == 8);
        assert_eq!(layout.starts.as_ref().unwrap().len(), 2);
        let err = prepare(extension_by_id("hockey").unwrap(), &ctx, None, &mut || 0.2).unwrap_err();
        assert!(err.starts_with("This track has no hockey rink"));
    }

    #[test]
    fn the_ball_game_board_and_its_calls() {
        let names: Vec<String> = ["You", "Mark"].iter().map(|s| s.to_string()).collect();
        let race = HudRace { started: true, trucks: vec![Default::default(), Default::default()], ..Default::default() };
        let state = json!({ "mode": "hockey", "score": [1, 0], "target": 3, "teams": [0, 1], "phase": "goal", "timer": 2, "event": { "kind": "goal", "team": 0, "scorer": 0, "own": -1 }, "events": 1, "left": null, "suddenDeath": false });
        let v = hud(&state, &race, &names, &tr, &HudMemory::default()).unwrap();
        assert_eq!(v.flashes, ["Red scores! (You)  1 - 0"]);
        assert_eq!(v.rows.as_ref().unwrap()[0], ["Red:", "1"]);
        let face = json!({ "mode": "hockey", "score": [1, 0], "target": 3, "teams": [0, 1], "phase": "faceoff", "events": 1, "suddenDeath": false });
        assert_eq!(hud(&face, &race, &names, &tr, &v.memory).unwrap().flashes, ["Face-off! First to 3"]);
        // Cops & Robbers' labels: the role on one line with the label (OpenMTM2's string).
        let cnr = json!({ "mode": "cops-robbers", "robber": 1 });
        let l = labels(&cnr, &names, &|i| Some(vec![names[i].clone()]));
        assert_eq!(l[1], Some(vec!["Mark\nRobber".to_string()]));
        assert_eq!(marks(&cnr, 2), [Some(COP_COLOUR.to_string()), Some(ROBBER_COLOUR.to_string())]);
        assert_eq!(marker_target(&cnr), 1);
    }
}
